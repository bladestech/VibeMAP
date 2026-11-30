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
        todo!()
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
    pub fn as_compound(&self) -> Option<Compound<'a>> { todo!() }
    pub fn as_list(&self) -> Option<List<'a>> { todo!() }
    pub fn as_str(&self) -> Option<NbtStr<'a>> { todo!() }
    pub fn as_long_array(&self) -> Option<LongArray<'a>> { todo!() }
    /// Byte/Short/Int/Long widened to i64.
    pub fn as_i64(&self) -> Option<i64> { todo!() }
}

/// Java "modified UTF-8" string bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NbtStr<'a>(pub &'a [u8]);

impl<'a> NbtStr<'a> {
    pub fn as_bytes(&self) -> &'a [u8] { self.0 }
    /// Fast path: returns `Some` without allocation if the bytes are valid UTF-8
    /// (true for all ASCII identifiers like block names).
    pub fn to_str(&self) -> Option<&'a str> { todo!() }
    /// Lossless decode of modified UTF-8 (handles encoded NUL and surrogate pairs).
    pub fn to_string_lossy(&self) -> String { todo!() }
}

/// Root of an NBT document. Parses the root tag header (type 10, name) and exposes the compound.
pub fn root(data: &[u8]) -> Result<Compound<'_>> {
    todo!()
}

/// A compound payload. `data` starts at the first entry and runs to (at least) the End tag.
#[derive(Debug, Clone, Copy)]
pub struct Compound<'a> {
    data: &'a [u8],
}

impl<'a> Compound<'a> {
    /// Find the first entry with this name. Linear scan, skipping other payloads.
    pub fn get(&self, name: &str) -> Result<Option<Value<'a>>> { todo!() }
    /// Iterate (name, value) pairs.
    pub fn iter(&self) -> CompoundIter<'a> { todo!() }
}

pub struct CompoundIter<'a> {
    data: &'a [u8],
    done: bool,
}

impl<'a> Iterator for CompoundIter<'a> {
    type Item = Result<(NbtStr<'a>, Value<'a>)>;
    fn next(&mut self) -> Option<Self::Item> { todo!() }
}

/// A list payload: element type + count + element bytes.
#[derive(Debug, Clone, Copy)]
pub struct List<'a> {
    elem: TagType,
    len: usize,
    data: &'a [u8],
}

impl<'a> List<'a> {
    pub fn elem_type(&self) -> TagType { self.elem }
    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }
    pub fn iter(&self) -> ListIter<'a> { todo!() }
}

pub struct ListIter<'a> {
    elem: TagType,
    remaining: usize,
    data: &'a [u8],
}

impl<'a> Iterator for ListIter<'a> {
    type Item = Result<Value<'a>>;
    fn next(&mut self) -> Option<Self::Item> { todo!() }
}

/// Big-endian i32 array view.
#[derive(Debug, Clone, Copy)]
pub struct IntArray<'a>(pub &'a [u8]);

impl<'a> IntArray<'a> {
    pub fn len(&self) -> usize { self.0.len() / 4 }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
    pub fn get(&self, i: usize) -> Option<i32> { todo!() }
}

/// Big-endian i64 array view. Hot path for packed block/biome/heightmap data.
#[derive(Debug, Clone, Copy)]
pub struct LongArray<'a>(pub &'a [u8]);

impl<'a> LongArray<'a> {
    pub fn len(&self) -> usize { self.0.len() / 8 }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
    /// Unchecked-by-contract fast accessor; returns 0 when out of range (never panics).
    #[inline]
    pub fn get_u64(&self, i: usize) -> u64 { todo!() }
}

/// Skip a payload of the given type, returning the remaining slice. Exposed for specialised walkers.
pub fn skip_payload(tag: TagType, data: &[u8]) -> Result<&[u8]> {
    todo!()
}
