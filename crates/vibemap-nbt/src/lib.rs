//! Zero-copy, lazy NBT reader for uncompressed big-endian (Java Edition) NBT.
//!
//! Design: nothing is parsed until asked for. A [`Compound`] is a borrowed slice positioned at
//! the first entry of a compound payload; [`Compound::get`] walks entries, skipping payloads of
//! non-matching tags without allocating. Long arrays are never copied: [`LongArray`] indexes the
//! raw big-endian bytes.
#![forbid(unsafe_code)]

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NbtError {
    #[error("unexpected end of data")]
    Eof,
    #[error("invalid tag type {0}")]
    BadTag(u8),
    #[error("root is not a compound")]
    RootNotCompound,
    #[error("nesting too deep")]
    TooDeep,
}

pub type Result<T> = std::result::Result<T, NbtError>;

/// Maximum nesting depth walked by a single skip. Deeper payloads yield [`NbtError::TooDeep`].
const MAX_DEPTH: usize = 512;

/// NBT tag type ids.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagType {
    End = 0,
    Byte = 1,
    Short = 2,
    Int = 3,
    Long = 4,
    Float = 5,
    Double = 6,
    ByteArray = 7,
    String = 8,
    List = 9,
    Compound = 10,
    IntArray = 11,
    LongArray = 12,
}

impl TagType {
    pub fn from_u8(v: u8) -> Result<Self> {
        Ok(match v {
            0 => Self::End,
            1 => Self::Byte,
            2 => Self::Short,
            3 => Self::Int,
            4 => Self::Long,
            5 => Self::Float,
            6 => Self::Double,
            7 => Self::ByteArray,
            8 => Self::String,
            9 => Self::List,
            10 => Self::Compound,
            11 => Self::IntArray,
            12 => Self::LongArray,
            other => return Err(NbtError::BadTag(other)),
        })
    }
}

/// A borrowed NBT value.
#[derive(Debug, Clone, Copy)]
pub enum Value<'a> {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(&'a [u8]),
    String(NbtStr<'a>),
    List(List<'a>),
    Compound(Compound<'a>),
    IntArray(IntArray<'a>),
    LongArray(LongArray<'a>),
}

impl<'a> Value<'a> {
    pub fn as_compound(&self) -> Option<Compound<'a>> {
        match *self {
            Value::Compound(c) => Some(c),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<List<'a>> {
        match *self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<NbtStr<'a>> {
        match *self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_long_array(&self) -> Option<LongArray<'a>> {
        match *self {
            Value::LongArray(l) => Some(l),
            _ => None,
        }
    }
    /// Byte/Short/Int/Long widened to i64.
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Value::Byte(v) => Some(i64::from(v)),
            Value::Short(v) => Some(i64::from(v)),
            Value::Int(v) => Some(i64::from(v)),
            Value::Long(v) => Some(v),
            _ => None,
        }
    }
}

/// Java "modified UTF-8" string bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NbtStr<'a>(pub &'a [u8]);

impl<'a> NbtStr<'a> {
    pub fn as_bytes(&self) -> &'a [u8] {
        self.0
    }
    /// Fast path: returns `Some` without allocation if the bytes are valid UTF-8
    /// (true for all ASCII identifiers like block names).
    pub fn to_str(&self) -> Option<&'a str> {
        std::str::from_utf8(self.0).ok()
    }
    /// Lossless decode of modified UTF-8 (handles encoded NUL and surrogate pairs).
    /// Invalid sequences and unpaired surrogates become U+FFFD.
    pub fn to_string_lossy(&self) -> String {
        if let Ok(s) = std::str::from_utf8(self.0) {
            return s.to_owned();
        }
        let units = decode_mutf8_units(self.0);
        char::decode_utf16(units)
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }
}

/// Decode modified UTF-8 into UTF-16 code units. Malformed bytes become U+FFFD units.
fn decode_mutf8_units(b: &[u8]) -> Vec<u16> {
    // Continuation byte at `k` (10xxxxxx), as its low 6 bits.
    let cont = |k: usize| b.get(k).filter(|&&x| x & 0xC0 == 0x80).map(|&x| u16::from(x & 0x3F));

    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let b0 = b[i];
        if b0 < 0x80 {
            out.push(u16::from(b0));
            i += 1;
        } else if b0 & 0xE0 == 0xC0 {
            // Two-byte form; also covers 0xC0 0x80 = encoded NUL.
            match cont(i + 1) {
                Some(c1) => {
                    out.push((u16::from(b0 & 0x1F) << 6) | c1);
                    i += 2;
                }
                None => {
                    out.push(0xFFFD);
                    i += 1;
                }
            }
        } else if b0 & 0xF0 == 0xE0 {
            // Three-byte form; surrogates arrive as two of these and are paired by the caller.
            match (cont(i + 1), cont(i + 2)) {
                (Some(c1), Some(c2)) => {
                    out.push((u16::from(b0 & 0x0F) << 12) | (c1 << 6) | c2);
                    i += 3;
                }
                _ => {
                    out.push(0xFFFD);
                    i += 1;
                }
            }
        } else {
            out.push(0xFFFD);
            i += 1;
        }
    }
    out
}

/// Root of an NBT document. Parses the root tag header (type 10, name) and exposes the compound.
pub fn root(data: &[u8]) -> Result<Compound<'_>> {
    let (&tag, rest) = data.split_first().ok_or(NbtError::Eof)?;
    if tag != TagType::Compound as u8 {
        return Err(NbtError::RootNotCompound);
    }
    let (_name, payload) = read_name(rest)?;
    Ok(Compound { data: payload })
}

/// A compound payload. `data` starts at the first entry and runs to (at least) the End tag.
#[derive(Debug, Clone, Copy)]
pub struct Compound<'a> {
    data: &'a [u8],
}

impl<'a> Compound<'a> {
    /// Find the first entry with this name. Linear scan, skipping other payloads.
    pub fn get(&self, name: &str) -> Result<Option<Value<'a>>> {
        let target = name.as_bytes();
        let mut d = self.data;
        loop {
            let (&t, rest) = d.split_first().ok_or(NbtError::Eof)?;
            if t == TagType::End as u8 {
                return Ok(None);
            }
            let tag = TagType::from_u8(t)?;
            let (key, payload) = read_name(rest)?;
            if key == target {
                return value_at(tag, payload).map(Some);
            }
            d = skip_inner(tag, payload, 0)?;
        }
    }

    /// Iterate (name, value) pairs. Iteration ends at the End tag; after an error it yields `None`.
    pub fn iter(&self) -> CompoundIter<'a> {
        CompoundIter {
            data: self.data,
            done: false,
        }
    }
}

pub struct CompoundIter<'a> {
    data: &'a [u8],
    done: bool,
}

impl<'a> Iterator for CompoundIter<'a> {
    type Item = Result<(NbtStr<'a>, Value<'a>)>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match next_entry(self.data) {
            Ok(Some((name, value, rest))) => {
                self.data = rest;
                Some(Ok((name, value)))
            }
            Ok(None) => {
                self.done = true;
                None
            }
            Err(e) => {
                self.done = true;
                Some(Err(e))
            }
        }
    }
}

/// A list payload: element type + count + element bytes.
#[derive(Debug, Clone, Copy)]
pub struct List<'a> {
    elem: TagType,
    len: usize,
    data: &'a [u8],
}

impl<'a> List<'a> {
    pub fn elem_type(&self) -> TagType {
        self.elem
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn iter(&self) -> ListIter<'a> {
        ListIter {
            elem: self.elem,
            remaining: self.len,
            data: self.data,
        }
    }
}

pub struct ListIter<'a> {
    elem: TagType,
    remaining: usize,
    data: &'a [u8],
}

impl<'a> Iterator for ListIter<'a> {
    type Item = Result<Value<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let (elem, data) = (self.elem, self.data);
        let res = value_at(elem, data).and_then(|v| skip_inner(elem, data, 0).map(|rest| (v, rest)));
        match res {
            Ok((v, rest)) => {
                self.data = rest;
                Some(Ok(v))
            }
            Err(e) => {
                self.remaining = 0;
                Some(Err(e))
            }
        }
    }
}

/// Big-endian i32 array view.
#[derive(Debug, Clone, Copy)]
pub struct IntArray<'a>(pub &'a [u8]);

impl<'a> IntArray<'a> {
    pub fn len(&self) -> usize {
        self.0.len() / 4
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn get(&self, i: usize) -> Option<i32> {
        let start = i.checked_mul(4)?;
        let bytes = <[u8; 4]>::try_from(self.0.get(start..)?.get(..4)?).ok()?;
        Some(i32::from_be_bytes(bytes))
    }
}

/// Big-endian i64 array view. Hot path for packed block/biome/heightmap data.
#[derive(Debug, Clone, Copy)]
pub struct LongArray<'a>(pub &'a [u8]);

impl<'a> LongArray<'a> {
    pub fn len(&self) -> usize {
        self.0.len() / 8
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Unchecked-by-contract fast accessor; returns 0 when out of range (never panics).
    #[inline]
    pub fn get_u64(&self, i: usize) -> u64 {
        i.checked_mul(8)
            .and_then(|s| self.0.get(s..))
            .and_then(|s| s.get(..8))
            .and_then(|b| <[u8; 8]>::try_from(b).ok())
            .map_or(0, u64::from_be_bytes)
    }
}

/// Skip a payload of the given type, returning the remaining slice. Exposed for specialised walkers.
pub fn skip_payload(tag: TagType, data: &[u8]) -> Result<&[u8]> {
    skip_inner(tag, data, 0)
}

// ---------------------------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------------------------

/// Split off exactly `n` bytes, or report `Eof`.
#[inline]
fn take(data: &[u8], n: usize) -> Result<(&[u8], &[u8])> {
    if data.len() < n {
        Err(NbtError::Eof)
    } else {
        Ok(data.split_at(n))
    }
}

/// Split off a fixed-size array.
#[inline]
fn read_bytes<const N: usize>(data: &[u8]) -> Result<([u8; N], &[u8])> {
    let (head, rest) = take(data, N)?;
    let arr = <[u8; N]>::try_from(head).map_err(|_| NbtError::Eof)?;
    Ok((arr, rest))
}

#[inline]
fn read_i32(data: &[u8]) -> Result<(i32, &[u8])> {
    let (b, rest) = read_bytes::<4>(data)?;
    Ok((i32::from_be_bytes(b), rest))
}

/// Length prefix of a `u16`-named string or name: `(bytes, rest)`.
#[inline]
fn read_name(data: &[u8]) -> Result<(&[u8], &[u8])> {
    let (len, rest) = read_bytes::<2>(data)?;
    take(rest, usize::from(u16::from_be_bytes(len)))
}

/// Length prefix of an array. Negative lengths are malformed and reported as `Eof`.
#[inline]
fn read_array_len(data: &[u8]) -> Result<(usize, &[u8])> {
    let (n, rest) = read_i32(data)?;
    if n < 0 {
        Err(NbtError::Eof)
    } else {
        Ok((n as usize, rest))
    }
}

/// Element type, element count and body of a list payload. Empty lists carry `End` as the element
/// type; negative counts are treated as zero (vanilla never writes them, but they are harmless).
#[inline]
fn list_header(data: &[u8]) -> Result<(TagType, usize, &[u8])> {
    let (&e, rest) = data.split_first().ok_or(NbtError::Eof)?;
    let elem = TagType::from_u8(e)?;
    let (n, body) = read_i32(rest)?;
    let len = if elem == TagType::End || n <= 0 {
        0
    } else {
        n as usize
    };
    Ok((elem, len, body))
}

/// Payload size of a fixed-width tag (`End` is zero-sized). `None` for variable-width tags.
#[inline]
fn fixed_payload_size(tag: TagType) -> Option<usize> {
    match tag {
        TagType::End => Some(0),
        TagType::Byte => Some(1),
        TagType::Short => Some(2),
        TagType::Int | TagType::Float => Some(4),
        TagType::Long | TagType::Double => Some(8),
        _ => None,
    }
}

#[inline]
fn skip_fixed(data: &[u8], n: usize) -> Result<&[u8]> {
    take(data, n).map(|(_, rest)| rest)
}

/// Materialise the value of a payload of type `tag`, without walking nested content. Compound and
/// list values only capture their start; their extent is computed by [`skip_inner`] when needed.
fn value_at(tag: TagType, data: &[u8]) -> Result<Value<'_>> {
    Ok(match tag {
        TagType::End => return Err(NbtError::BadTag(0)),
        TagType::Byte => Value::Byte(i8::from_be_bytes(read_bytes::<1>(data)?.0)),
        TagType::Short => Value::Short(i16::from_be_bytes(read_bytes::<2>(data)?.0)),
        TagType::Int => Value::Int(i32::from_be_bytes(read_bytes::<4>(data)?.0)),
        TagType::Long => Value::Long(i64::from_be_bytes(read_bytes::<8>(data)?.0)),
        TagType::Float => Value::Float(f32::from_bits(u32::from_be_bytes(read_bytes::<4>(data)?.0))),
        TagType::Double => Value::Double(f64::from_bits(u64::from_be_bytes(read_bytes::<8>(data)?.0))),
        TagType::ByteArray => {
            let (n, rest) = read_array_len(data)?;
            Value::ByteArray(take(rest, n)?.0)
        }
        TagType::String => {
            let (s, _) = read_name(data)?;
            Value::String(NbtStr(s))
        }
        TagType::List => {
            let (elem, len, body) = list_header(data)?;
            Value::List(List {
                elem,
                len,
                data: body,
            })
        }
        TagType::Compound => Value::Compound(Compound { data }),
        TagType::IntArray => {
            let (n, rest) = read_array_len(data)?;
            let nbytes = n.checked_mul(4).ok_or(NbtError::Eof)?;
            Value::IntArray(IntArray(take(rest, nbytes)?.0))
        }
        TagType::LongArray => {
            let (n, rest) = read_array_len(data)?;
            let nbytes = n.checked_mul(8).ok_or(NbtError::Eof)?;
            Value::LongArray(LongArray(take(rest, nbytes)?.0))
        }
    })
}

/// Read the next entry of a compound: `(name, value, rest_after_entry)`, or `None` at End.
fn next_entry(data: &[u8]) -> Result<Option<(NbtStr<'_>, Value<'_>, &[u8])>> {
    let (&t, rest) = data.split_first().ok_or(NbtError::Eof)?;
    if t == TagType::End as u8 {
        return Ok(None);
    }
    let tag = TagType::from_u8(t)?;
    let (name, payload) = read_name(rest)?;
    let value = value_at(tag, payload)?;
    let after = skip_inner(tag, payload, 0)?;
    Ok(Some((NbtStr(name), value, after)))
}

/// Skip one payload of type `tag`. `depth` counts nested compounds/lists; exceeding
/// [`MAX_DEPTH`] yields `TooDeep`.
fn skip_inner(tag: TagType, data: &[u8], depth: usize) -> Result<&[u8]> {
    if depth > MAX_DEPTH {
        return Err(NbtError::TooDeep);
    }
    if let Some(n) = fixed_payload_size(tag) {
        return skip_fixed(data, n);
    }
    match tag {
        TagType::ByteArray => {
            let (n, rest) = read_array_len(data)?;
            skip_fixed(rest, n)
        }
        TagType::String => {
            let (_, rest) = read_name(data)?;
            Ok(rest)
        }
        TagType::IntArray => {
            let (n, rest) = read_array_len(data)?;
            skip_fixed(rest, n.checked_mul(4).ok_or(NbtError::Eof)?)
        }
        TagType::LongArray => {
            let (n, rest) = read_array_len(data)?;
            skip_fixed(rest, n.checked_mul(8).ok_or(NbtError::Eof)?)
        }
        TagType::List => {
            let (elem, len, body) = list_header(data)?;
            skip_elements(elem, len, body, depth + 1)
        }
        TagType::Compound => {
            let mut d = data;
            let next_depth = depth + 1;
            if next_depth > MAX_DEPTH {
                // Only reject if the compound actually has a child entry (matching recursive check).
                let (&t, _) = d.split_first().ok_or(NbtError::Eof)?;
                if t == TagType::End as u8 {
                    return Ok(&d[1..]);
                }
                return Err(NbtError::TooDeep);
            }
            loop {
                let (&t, rest) = d.split_first().ok_or(NbtError::Eof)?;
                if t == TagType::End as u8 {
                    return Ok(rest);
                }
                // Fast inline paths for common leaf tags inside compounds (Strings and fixed-width
                // scalars) avoid recursive `skip_inner` dispatch on every property/field.
                let (_, payload) = read_name(rest)?;
                d = match t {
                    1 => skip_fixed(payload, 1)?,
                    2 => skip_fixed(payload, 2)?,
                    3 | 5 => skip_fixed(payload, 4)?,
                    4 | 6 => skip_fixed(payload, 8)?,
                    8 => read_name(payload)?.1,
                    7 => {
                        let (n, r) = read_array_len(payload)?;
                        skip_fixed(r, n)?
                    }
                    11 => {
                        let (n, r) = read_array_len(payload)?;
                        skip_fixed(r, n.checked_mul(4).ok_or(NbtError::Eof)?)?
                    }
                    12 => {
                        let (n, r) = read_array_len(payload)?;
                        skip_fixed(r, n.checked_mul(8).ok_or(NbtError::Eof)?)?
                    }
                    9 => {
                        let (elem, len, body) = list_header(payload)?;
                        skip_elements(elem, len, body, next_depth + 1)?
                    }
                    10 => skip_inner(TagType::Compound, payload, next_depth)?,
                    other => return Err(NbtError::BadTag(other)),
                };
            }
        }
        // Fixed-width tags were handled above.
        _ => Err(NbtError::BadTag(tag as u8)),
    }
}

/// Skip `len` consecutive payloads of type `elem`.
fn skip_elements(elem: TagType, len: usize, data: &[u8], depth: usize) -> Result<&[u8]> {
    if let Some(size) = fixed_payload_size(elem) {
        let total = len.checked_mul(size).ok_or(NbtError::Eof)?;
        return skip_fixed(data, total);
    }
    let mut d = data;
    if elem == TagType::String {
        for _ in 0..len {
            let (_, rest) = read_name(d)?;
            d = rest;
        }
        return Ok(d);
    }
    for _ in 0..len {
        d = skip_inner(elem, d, depth)?;
    }
    Ok(d)
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic NBT writer. Everything here builds big-endian bytes by hand so the reader is
    // checked against an independent encoder.

    /// `u16` length prefix followed by the bytes (used for names and TAG_String payloads).
    fn name_bytes(name: &str) -> Vec<u8> {
        let mut v = (name.len() as u16).to_be_bytes().to_vec();
        v.extend_from_slice(name.as_bytes());
        v
    }

    /// A named entry inside a compound: tag byte, name, payload.
    fn entry(tag: u8, name: &str, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![tag];
        v.extend(name_bytes(name));
        v.extend_from_slice(payload);
        v
    }

    /// Compound payload: the given entries followed by the End tag.
    fn compound(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut v = entries.concat();
        v.push(0);
        v
    }

    /// List payload with an explicit (possibly negative) count.
    fn raw_list(elem: u8, len: i32, body: &[u8]) -> Vec<u8> {
        let mut v = vec![elem];
        v.extend(len.to_be_bytes());
        v.extend_from_slice(body);
        v
    }

    /// List payload with the element payloads already encoded.
    fn list(elem: u8, items: &[Vec<u8>]) -> Vec<u8> {
        raw_list(elem, items.len() as i32, &items.concat())
    }

    fn byte_array(bytes: &[u8]) -> Vec<u8> {
        let mut v = (bytes.len() as i32).to_be_bytes().to_vec();
        v.extend_from_slice(bytes);
        v
    }

    fn int_array(vals: &[i32]) -> Vec<u8> {
        let mut v = (vals.len() as i32).to_be_bytes().to_vec();
        for x in vals {
            v.extend(x.to_be_bytes());
        }
        v
    }

    fn long_array(vals: &[i64]) -> Vec<u8> {
        let mut v = (vals.len() as i32).to_be_bytes().to_vec();
        for x in vals {
            v.extend(x.to_be_bytes());
        }
        v
    }

    /// Full document: root tag (10), empty root name, then the compound payload.
    fn doc(payload: &[u8]) -> Vec<u8> {
        let mut v = vec![TagType::Compound as u8];
        v.extend(name_bytes(""));
        v.extend_from_slice(payload);
        v
    }

    /// Document covering every tag type, with nested compounds and lists.
    fn sample_doc() -> Vec<u8> {
        let inner = compound(&[
            entry(TagType::Int as u8, "x", &7i32.to_be_bytes()),
            entry(TagType::String as u8, "s", &name_bytes("h\u{e9}")),
        ]);
        let items = vec![
            compound(&[entry(TagType::Long as u8, "id", &9i64.to_be_bytes())]),
            compound(&[]),
        ];
        doc(&compound(&[
            entry(TagType::Byte as u8, "b", &[5]),
            entry(TagType::Short as u8, "sh", &(-3i16).to_be_bytes()),
            entry(TagType::Compound as u8, "c", &inner),
            entry(TagType::List as u8, "l", &list(TagType::Compound as u8, &items)),
            entry(TagType::ByteArray as u8, "ba", &byte_array(&[1, 2, 3])),
            entry(TagType::IntArray as u8, "ia", &int_array(&[1, 2])),
            entry(TagType::LongArray as u8, "la", &long_array(&[1, -1])),
            entry(TagType::Float as u8, "f", &1.5f32.to_be_bytes()),
            entry(TagType::Double as u8, "d", &(-2.25f64).to_be_bytes()),
        ]))
    }

    /// Fully walks a compound, recursing into every compound and list. Touches every byte of the
    /// document, so any truncation must surface as an error here.
    fn walk(c: Compound<'_>) -> Result<usize> {
        let mut n = 0;
        for item in c.iter() {
            let (_, v) = item?;
            n += 1 + walk_value(v)?;
        }
        Ok(n)
    }

    fn walk_value(v: Value<'_>) -> Result<usize> {
        match v {
            Value::Compound(c) => walk(c),
            Value::List(l) => {
                let mut n = 0;
                for item in l.iter() {
                    n += walk_value(item?)?;
                }
                Ok(n)
            }
            _ => Ok(0),
        }
    }

    fn get_ok<'a>(c: Compound<'a>, key: &str) -> Value<'a> {
        c.get(key).unwrap().unwrap()
    }

    #[test]
    fn tag_type_from_u8_covers_valid_and_invalid_ids() {
        for v in 0..=12u8 {
            assert_eq!(TagType::from_u8(v).unwrap() as u8, v);
        }
        for v in 13..=255u8 {
            assert_eq!(TagType::from_u8(v), Err(NbtError::BadTag(v)));
        }
    }

    #[test]
    fn all_tag_types_read_back() {
        let d = sample_doc();
        let r = root(&d).unwrap();

        assert!(matches!(get_ok(r, "b"), Value::Byte(5)));
        assert!(matches!(get_ok(r, "sh"), Value::Short(-3)));
        assert!(matches!(get_ok(r, "f"), Value::Float(f) if f == 1.5));
        assert!(matches!(get_ok(r, "d"), Value::Double(f) if f == -2.25));

        match get_ok(r, "ba") {
            Value::ByteArray(b) => assert_eq!(b, &[1u8, 2, 3][..]),
            other => panic!("expected ByteArray, got {other:?}"),
        }

        match get_ok(r, "ia") {
            Value::IntArray(ia) => {
                assert_eq!(ia.len(), 2);
                assert_eq!(ia.get(0), Some(1));
                assert_eq!(ia.get(1), Some(2));
                assert_eq!(ia.get(2), None);
            }
            other => panic!("expected IntArray, got {other:?}"),
        }

        let la = get_ok(r, "la").as_long_array().unwrap();
        assert_eq!(la.len(), 2);
        assert_eq!(la.get_u64(0), 1);
        assert_eq!(la.get_u64(1) as i64, -1);

        match get_ok(r, "c") {
            Value::Compound(c) => {
                assert!(matches!(get_ok(c, "x"), Value::Int(7)));
                let s = get_ok(c, "s").as_str().unwrap();
                assert_eq!(s.to_str(), Some("h\u{e9}"));
            }
            other => panic!("expected Compound, got {other:?}"),
        }
    }

    #[test]
    fn as_helpers_return_none_on_wrong_type() {
        let d = sample_doc();
        let r = root(&d).unwrap();
        let b = get_ok(r, "b");
        assert!(b.as_compound().is_none());
        assert!(b.as_list().is_none());
        assert!(b.as_str().is_none());
        assert!(b.as_long_array().is_none());
        assert_eq!(b.as_i64(), Some(5));
        assert_eq!(get_ok(r, "sh").as_i64(), Some(-3));
        assert_eq!(get_ok(r, "f").as_i64(), None);
        assert_eq!(get_ok(r, "c").as_i64(), None);
        assert!(get_ok(r, "c").as_compound().is_some());
        assert!(get_ok(r, "l").as_list().is_some());
    }

    #[test]
    fn long_values_are_read_as_i64() {
        let d = doc(&compound(&[entry(TagType::Long as u8, "v", &i64::MIN.to_be_bytes())]));
        let r = root(&d).unwrap();
        assert_eq!(get_ok(r, "v").as_i64(), Some(i64::MIN));
    }

    #[test]
    fn list_of_compounds_iterates_and_gets() {
        let d = sample_doc();
        let r = root(&d).unwrap();
        let l = get_ok(r, "l").as_list().unwrap();
        assert_eq!(l.elem_type(), TagType::Compound);
        assert_eq!(l.len(), 2);
        assert!(!l.is_empty());

        let items: Vec<Value> = l.iter().map(|v| v.unwrap()).collect();
        assert_eq!(items.len(), 2);
        let first = items[0].as_compound().unwrap();
        assert!(matches!(get_ok(first, "id"), Value::Long(9)));
        assert!(first.get("missing").unwrap().is_none());
        let second = items[1].as_compound().unwrap();
        assert_eq!(second.iter().count(), 0);
    }

    #[test]
    fn list_of_scalars_and_arrays() {
        let body = list(TagType::Int as u8, &[1i32.to_be_bytes().to_vec(), (-2i32).to_be_bytes().to_vec()]);
        let arrays = list(TagType::ByteArray as u8, &[byte_array(&[9]), byte_array(&[])]);
        let d = doc(&compound(&[
            entry(TagType::List as u8, "ints", &body),
            entry(TagType::List as u8, "arrays", &arrays),
        ]));
        let r = root(&d).unwrap();

        let ints: Vec<i64> = get_ok(r, "ints")
            .as_list()
            .unwrap()
            .iter()
            .map(|v| v.unwrap().as_i64().unwrap())
            .collect();
        assert_eq!(ints, vec![1, -2]);

        let arr: Vec<usize> = get_ok(r, "arrays")
            .as_list()
            .unwrap()
            .iter()
            .map(|v| match v.unwrap() {
                Value::ByteArray(b) => b.len(),
                other => panic!("expected ByteArray, got {other:?}"),
            })
            .collect();
        assert_eq!(arr, vec![1, 0]);
        walk(r).unwrap();
    }

    #[test]
    fn empty_list_with_end_type() {
        let d = doc(&compound(&[entry(TagType::List as u8, "e", &list(0, &[]))]));
        let r = root(&d).unwrap();
        let l = get_ok(r, "e").as_list().unwrap();
        assert_eq!(l.elem_type(), TagType::End);
        assert_eq!(l.len(), 0);
        assert!(l.is_empty());
        assert_eq!(l.iter().count(), 0);
        assert_eq!(walk(r), Ok(1));
    }

    #[test]
    fn negative_list_length_is_treated_as_empty() {
        let d = doc(&compound(&[
            entry(TagType::List as u8, "neg", &raw_list(TagType::Int as u8, -1, &[])),
            entry(TagType::Int as u8, "after", &5i32.to_be_bytes()),
        ]));
        let r = root(&d).unwrap();
        let l = get_ok(r, "neg").as_list().unwrap();
        assert_eq!(l.len(), 0);
        assert_eq!(l.iter().count(), 0);
        // The following entry must still be reachable: nothing was consumed for the empty list.
        assert!(matches!(get_ok(r, "after"), Value::Int(5)));
        assert_eq!(walk(r), Ok(2));
    }

    #[test]
    fn get_missing_and_near_miss_keys() {
        let d = sample_doc();
        let r = root(&d).unwrap();
        assert!(r.get("nope").unwrap().is_none());
        assert!(r.get("").unwrap().is_none());
        // Prefixes and extensions of existing names must not match.
        assert!(r.get("b2").unwrap().is_none());
        assert!(r.get("ba ").unwrap().is_none());

        let empty_doc = doc(&compound(&[]));
        let empty = root(&empty_doc).unwrap();
        assert!(empty.get("anything").unwrap().is_none());
        assert_eq!(empty.iter().count(), 0);
    }

    #[test]
    fn iter_yields_entries_in_order() {
        let d = sample_doc();
        let r = root(&d).unwrap();
        let names: Vec<String> = r
            .iter()
            .map(|e| e.unwrap().0.to_string_lossy())
            .collect();
        assert_eq!(names, ["b", "sh", "c", "l", "ba", "ia", "la", "f", "d"]);
        // 9 top-level entries, 2 inside "c", and 1 inside the first element of "l" (list elements
        // are not entries themselves, and the second element is empty).
        assert_eq!(walk(r).unwrap(), 9 + 2 + 1);
    }

    #[test]
    fn get_skips_large_nested_structures() {
        let big_items: Vec<Vec<u8>> = (0..5000i32)
            .map(|i| {
                compound(&[
                    entry(TagType::Int as u8, "v", &i.to_be_bytes()),
                    entry(
                        TagType::Compound as u8,
                        "nest",
                        &compound(&[entry(TagType::List as u8, "inner", &list(TagType::Compound as u8, &[compound(&[])]))]),
                    ),
                ])
            })
            .collect();
        let bytes: Vec<Vec<u8>> = (0..1000).map(|_| byte_array(&[1, 2, 3])).collect();
        let d = doc(&compound(&[
            entry(TagType::List as u8, "big", &list(TagType::Compound as u8, &big_items)),
            entry(TagType::List as u8, "bytes", &list(TagType::ByteArray as u8, &bytes)),
            entry(TagType::Int as u8, "after", &42i32.to_be_bytes()),
            entry(TagType::Compound as u8, "tail", &compound(&[entry(TagType::String as u8, "s", &name_bytes("ok"))])),
        ]));
        let r = root(&d).unwrap();

        assert!(matches!(get_ok(r, "after"), Value::Int(42)));
        let tail = get_ok(r, "tail").as_compound().unwrap();
        assert_eq!(get_ok(tail, "s").as_str().unwrap().to_str(), Some("ok"));
        // Top level: 4 entries. Each "big" element holds v, nest and inner (3). "bytes" adds
        // nothing to the count. "tail" holds one entry.
        assert_eq!(walk(r).unwrap(), 4 + 5000 * 3 + 1);
    }

    #[test]
    fn root_errors() {
        assert_eq!(root(&[]).err(), Some(NbtError::Eof));
        assert_eq!(root(&[TagType::Compound as u8]).err(), Some(NbtError::Eof));
        assert_eq!(root(&[TagType::List as u8, 0, 0]).err(), Some(NbtError::RootNotCompound));
        assert_eq!(root(&[TagType::End as u8, 0, 0]).err(), Some(NbtError::RootNotCompound));
        assert_eq!(root(&[99, 0, 0]).err(), Some(NbtError::RootNotCompound));
        let named = {
            let mut v = vec![TagType::Compound as u8];
            v.extend(name_bytes("Level"));
            v.extend(compound(&[]));
            v
        };
        assert_eq!(root(&named).unwrap().iter().count(), 0);
    }

    #[test]
    fn truncated_at_every_offset_errors_without_panicking() {
        let d = sample_doc();
        assert!(walk(root(&d).unwrap()).is_ok());
        for k in 0..d.len() {
            let res = root(&d[..k]).and_then(walk);
            assert!(res.is_err(), "truncation at {k} of {} did not error", d.len());
        }
    }

    #[test]
    fn truncated_iteration_yields_error_then_none() {
        let raw = [TagType::Int as u8, 0, 1, b'a', 0, 0, 0];
        let d = doc(&raw);
        let mut it = root(&d).unwrap().iter();
        assert_eq!(it.next().map(|r| r.err()), Some(Some(NbtError::Eof)));
        assert!(it.next().is_none());
    }

    #[test]
    fn negative_array_lengths_are_errors() {
        let bad = doc(&compound(&[entry(TagType::ByteArray as u8, "b", &(-1i32).to_be_bytes())]));
        let r = root(&bad).unwrap();
        assert_eq!(r.get("b").err(), Some(NbtError::Eof));
        assert_eq!(walk(r), Err(NbtError::Eof));

        let bad_int = doc(&compound(&[entry(TagType::IntArray as u8, "i", &(-5i32).to_be_bytes())]));
        assert_eq!(walk(root(&bad_int).unwrap()), Err(NbtError::Eof));

        let bad_long = doc(&compound(&[entry(TagType::LongArray as u8, "l", &i32::MIN.to_be_bytes())]));
        assert_eq!(walk(root(&bad_long).unwrap()), Err(NbtError::Eof));

        let bad_in_list = doc(&compound(&[entry(
            TagType::List as u8,
            "l",
            &list(TagType::ByteArray as u8, &[(-1i32).to_be_bytes().to_vec()]),
        )]));
        assert_eq!(walk(root(&bad_in_list).unwrap()), Err(NbtError::Eof));
    }

    #[test]
    fn invalid_tag_ids_are_errors() {
        let bad_entry = doc(&[13, 0, 1, b'x', 0]);
        assert_eq!(walk(root(&bad_entry).unwrap()), Err(NbtError::BadTag(13)));
        assert_eq!(root(&bad_entry).unwrap().get("x").err(), Some(NbtError::BadTag(13)));

        let bad_elem = doc(&compound(&[entry(TagType::List as u8, "l", &raw_list(42, 1, &[0]))]));
        assert_eq!(walk(root(&bad_elem).unwrap()), Err(NbtError::BadTag(42)));
    }

    #[test]
    fn skip_payload_matches_encoded_length() {
        let d = sample_doc();
        let payload = &d[3..]; // skip root tag and empty name
        assert_eq!(skip_payload(TagType::Compound, payload).unwrap(), &[][..]);
        assert_eq!(skip_payload(TagType::Int, &[0, 0, 0, 1, 9]).unwrap(), &[9][..]);
        assert_eq!(skip_payload(TagType::Int, &[0, 0, 1]), Err(NbtError::Eof));
        assert_eq!(skip_payload(TagType::End, &[7]).unwrap(), &[7][..]);
    }

    fn nested_doc(depth: usize) -> Vec<u8> {
        let mut payload = compound(&[]);
        for _ in 0..depth {
            payload = compound(&[entry(TagType::Compound as u8, "c", &payload)]);
        }
        doc(&payload)
    }

    #[test]
    fn deep_nesting_within_limit_is_walkable() {
        let d = nested_doc(100);
        let r = root(&d).unwrap();
        assert!(r.get("c").unwrap().is_some());
        assert_eq!(walk(r), Ok(100));
        assert_eq!(skip_payload(TagType::Compound, &d[3..]).unwrap(), &[][..]);
    }

    #[test]
    fn deep_nesting_beyond_limit_is_rejected() {
        let d = nested_doc(600);
        let r = root(&d).unwrap();
        // Lazy: a direct lookup of the outer entry does not walk the nested content.
        assert!(r.get("c").unwrap().is_some());
        assert_eq!(walk(r), Err(NbtError::TooDeep));
        assert_eq!(skip_payload(TagType::Compound, &d[3..]), Err(NbtError::TooDeep));
    }

    #[test]
    fn deep_nesting_of_lists_is_limited() {
        // Innermost: an empty list (End element type). Each level wraps it in a list of lists.
        let mut payload = raw_list(TagType::End as u8, 0, &[]);
        for _ in 0..600 {
            payload = raw_list(TagType::List as u8, 1, &payload);
        }
        assert_eq!(skip_payload(TagType::List, &payload), Err(NbtError::TooDeep));
    }

    #[test]
    fn nbtstr_ascii_fast_path() {
        let s = NbtStr(b"minecraft:stone");
        assert_eq!(s.to_str(), Some("minecraft:stone"));
        assert_eq!(s.to_string_lossy(), "minecraft:stone");
        assert_eq!(s.as_bytes(), b"minecraft:stone");
    }

    #[test]
    fn modified_utf8_nul_and_multibyte() {
        // 0xC0 0x80 is the Java encoding of U+0000.
        let s = NbtStr(&[b'a', 0xC0, 0x80, b'b']);
        assert_eq!(s.to_str(), None);
        assert_eq!(s.to_string_lossy(), "a\0b");

        // U+00E9 (two bytes) and U+20AC (three bytes) are plain UTF-8 in both encodings.
        assert_eq!(NbtStr("\u{e9}".as_bytes()).to_str(), Some("\u{e9}"));
        assert_eq!(NbtStr("\u{20ac}".as_bytes()).to_string_lossy(), "\u{20ac}");
    }

    #[test]
    fn modified_utf8_surrogate_pairs_combine() {
        // U+1F600 is UTF-16 D83D DE00. Modified UTF-8 encodes each surrogate as three bytes.
        let bytes = [0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80];
        let s = NbtStr(&bytes);
        assert_eq!(s.to_str(), None);
        assert_eq!(s.to_string_lossy(), "\u{1F600}");
        // Mixed with ASCII around the pair.
        let mixed = [b'x', 0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80, b'y'];
        assert_eq!(NbtStr(&mixed).to_string_lossy(), "x\u{1F600}y");
    }

    #[test]
    fn modified_utf8_invalid_input_becomes_replacement() {
        // Lone high surrogate.
        assert_eq!(NbtStr(&[0xED, 0xA0, 0xBD]).to_string_lossy(), "\u{FFFD}");
        // Lone low surrogate.
        assert_eq!(NbtStr(&[0xED, 0xB8, 0x80]).to_string_lossy(), "\u{FFFD}");
        // Invalid lead byte.
        assert_eq!(NbtStr(&[b'a', 0xFF, b'b']).to_string_lossy(), "a\u{FFFD}b");
        // Truncated three-byte sequence: each byte that cannot form a sequence is replaced.
        assert_eq!(NbtStr(&[b'a', 0xE2, 0x82]).to_string_lossy(), "a\u{FFFD}\u{FFFD}");
        // Truncated two-byte sequence at the end.
        assert_eq!(NbtStr(&[0xC3]).to_string_lossy(), "\u{FFFD}");
        // Empty input.
        assert_eq!(NbtStr(&[]).to_str(), Some(""));
        assert_eq!(NbtStr(&[]).to_string_lossy(), "");
    }

    #[test]
    fn long_array_get_u64_bounds() {
        let bytes: Vec<u8> = [1i64, -2].iter().flat_map(|v| v.to_be_bytes()).collect();
        let la = LongArray(&bytes);
        assert_eq!(la.len(), 2);
        assert!(!la.is_empty());
        assert_eq!(la.get_u64(0), 1);
        assert_eq!(la.get_u64(1), (-2i64) as u64);
        assert_eq!(la.get_u64(2), 0);
        assert_eq!(la.get_u64(usize::MAX), 0);

        // Trailing partial element is not counted and not readable.
        let mut partial = bytes.clone();
        partial.extend_from_slice(&[0xFF, 0xFF, 0xFF]);
        let lp = LongArray(&partial);
        assert_eq!(lp.len(), 2);
        assert_eq!(lp.get_u64(2), 0);

        let empty = LongArray(&[]);
        assert!(empty.is_empty());
        assert_eq!(empty.get_u64(0), 0);
    }

    #[test]
    fn int_array_get_bounds() {
        let bytes = [0, 0, 0, 5, 0xFF, 0xFF, 0xFF, 0xFE, 0, 0];
        let ia = IntArray(&bytes);
        assert_eq!(ia.len(), 2);
        assert_eq!(ia.get(0), Some(5));
        assert_eq!(ia.get(1), Some(-2));
        assert_eq!(ia.get(2), None);
        assert_eq!(ia.get(usize::MAX), None);
        assert!(IntArray(&[]).is_empty());
    }

    #[test]
    fn lookup_returns_first_match() {
        // Lookup stops at the first matching entry even if later entries share the name.
        let d = doc(&compound(&[
            entry(TagType::Int as u8, "k", &1i32.to_be_bytes()),
            entry(TagType::Int as u8, "k", &2i32.to_be_bytes()),
        ]));
        assert!(matches!(root(&d).unwrap().get("k").unwrap(), Some(Value::Int(1))));
    }
}
