//! Anvil region file (`r.<x>.<z>.mca`) access.
//!
//! Layout: 4 KiB sector-based file. Bytes 0..4096 hold 1024 big-endian u32 location entries
//! (`offset_sectors << 8 | sector_count`), bytes 4096..8192 hold 1024 big-endian u32 timestamps.
//! Chunk index = `(cx & 31) + (cz & 31) * 32`. A chunk record is a u32 BE length (including the
//! compression byte), a compression byte, then the payload. Compression ids: 1 gzip, 2 zlib,
//! 3 none, 4 LZ4 (lz4-java `LZ4Block` stream framing), 127 custom (unsupported). If bit 128 is set
//! the payload lives in an external file `c.<cx>.<cz>.mcc` next to the region file (absolute
//! chunk coords), compressed with `id & 127`.
//!
//! Files are read with positioned reads (no mmap). The server may keep writing or resizing a
//! region file while we read it: every read is bounds-checked, and a read that hits end of file
//! is reported as `OutOfBounds`, never a panic.
#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AnvilError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("region header truncated")]
    TruncatedHeader,
    #[error("chunk record out of bounds")]
    OutOfBounds,
    #[error("unsupported compression {0}")]
    UnsupportedCompression(u8),
    #[error("decompression failed: {0}")]
    Decompress(String),
    #[error("bad region file name")]
    BadName,
}

pub type Result<T> = std::result::Result<T, AnvilError>;

const HEADER_LEN: usize = 8192;
const SECTOR_LEN: usize = 4096;
/// Upper bound on a single decompressed LZ4 block. Real chunks are around 1 MiB; this only
/// guards against garbage length fields causing huge allocations.
const MAX_LZ4_BLOCK: usize = 32 << 20;

/// Region coordinates parsed from a file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RegionPos {
    pub x: i32,
    pub z: i32,
}

impl RegionPos {
    /// Parse `r.<x>.<z>.mca`.
    pub fn from_file_name(name: &str) -> Result<Self> {
        let body = name
            .strip_prefix("r.")
            .and_then(|s| s.strip_suffix(".mca"))
            .ok_or(AnvilError::BadName)?;
        let (x, z) = body.split_once('.').ok_or(AnvilError::BadName)?;
        Ok(Self { x: parse_coord(x)?, z: parse_coord(z)? })
    }
    pub fn file_name(&self) -> String { format!("r.{}.{}.mca", self.x, self.z) }
}

/// Strict decimal integer: optional leading '-', then one or more ASCII digits.
fn parse_coord(s: &str) -> Result<i32> {
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AnvilError::BadName);
    }
    s.parse::<i32>().map_err(|_| AnvilError::BadName)
}

/// List all region files in a directory (unsorted). Ignores non-matching names.
pub fn list_regions(dir: &Path) -> Result<Vec<(RegionPos, PathBuf)>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Ok(pos) = RegionPos::from_file_name(name) {
            out.push((pos, entry.path()));
        }
    }
    Ok(out)
}

/// A region file opened for positioned reads. Cheap to open; header parsed eagerly (8 KiB).
/// `Sync`: concurrent `read_chunk` calls on one region are fine, since every read names its offset.
pub struct Region {
    pos: RegionPos,
    path: PathBuf,
    file: File,
    /// File length at open time. The file may shrink later, so reads are still checked.
    len: u64,
    /// Whole file contents when opened with [`Region::open_buffered`]: chunks are sliced from
    /// memory with no per-chunk syscalls.
    mem: Option<Vec<u8>>,
    locations: [u32; 1024],
    timestamps: [u32; 1024],
}

/// Fill `buf` from `file` at `offset` without touching a shared cursor.
#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

/// Fill `buf` from `file` at `offset`. `seek_read` moves the handle's cursor, but every call
/// names its own offset, so concurrent readers do not interfere.
#[cfg(windows)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match file.seek_read(buf, offset) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                offset += n as u64;
                buf = &mut buf[n..];
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
compile_error!("vibemap-anvil needs positioned file reads (unix or windows)");

/// A read that hits end of file means the file shrank under us: report it as out of bounds.
fn map_short_read(e: io::Error) -> AnvilError {
    if e.kind() == io::ErrorKind::UnexpectedEof {
        AnvilError::OutOfBounds
    } else {
        AnvilError::Io(e)
    }
}

/// Big-endian u32 at `off`, or 0 if the bytes are not present.
#[inline]
fn be_u32_at(bytes: &[u8], off: usize) -> u32 {
    bytes
        .get(off..off + 4)
        .and_then(|c| <[u8; 4]>::try_from(c).ok())
        .map_or(0, u32::from_be_bytes)
}

/// Index into the 32x32 header tables, or None for coordinates outside 0..32.
#[inline]
fn chunk_index(lx: u32, lz: u32) -> Option<usize> {
    if lx < 32 && lz < 32 { Some((lx + lz * 32) as usize) } else { None }
}

/// `(sector_offset, sector_count)` for a location entry, or None if the entry is absent.
/// Offsets inside the header (sectors 0 and 1) are treated as absent.
#[inline]
fn entry_span(entry: u32) -> Option<(usize, usize)> {
    let sector = (entry >> 8) as usize;
    let count = (entry & 0xFF) as usize;
    if sector < 2 || count == 0 { None } else { Some((sector, count)) }
}

impl Region {
    pub fn open(path: &Path) -> Result<Self> {
        let name = path.file_name().and_then(|n| n.to_str()).ok_or(AnvilError::BadName)?;
        let pos = RegionPos::from_file_name(name)?;
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut locations = [0u32; 1024];
        let mut timestamps = [0u32; 1024];
        if len == 0 {
            return Ok(Self { pos, path: path.to_path_buf(), file, len, mem: None, locations, timestamps });
        }
        if len < HEADER_LEN as u64 {
            return Err(AnvilError::TruncatedHeader);
        }
        let mut header = [0u8; HEADER_LEN];
        read_exact_at(&file, &mut header, 0).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                AnvilError::TruncatedHeader
            } else {
                AnvilError::Io(e)
            }
        })?;
        for (i, slot) in locations.iter_mut().enumerate() {
            *slot = be_u32_at(&header, i * 4);
        }
        for (i, slot) in timestamps.iter_mut().enumerate() {
            *slot = be_u32_at(&header, SECTOR_LEN + i * 4);
        }
        Ok(Self { pos, path: path.to_path_buf(), file, len, mem: None, locations, timestamps })
    }

    /// Open and read the whole file into `buf` (reused, cleared first) with one sequential read.
    /// Much cheaper than per-chunk positioned reads when most chunks will be read. Reclaim the
    /// buffer with [`Region::into_buffer`].
    pub fn open_buffered(path: &Path, mut buf: Vec<u8>) -> Result<Self> {
        let name = path.file_name().and_then(|n| n.to_str()).ok_or(AnvilError::BadName)?;
        let pos = RegionPos::from_file_name(name)?;
        let mut file = File::open(path)?;
        let hint = file.metadata().map(|m| m.len() as usize).unwrap_or(0);
        buf.clear();
        if buf.capacity() < hint {
            buf.reserve(hint - buf.len());
        }
        file.read_to_end(&mut buf)?;
        let len = buf.len() as u64;
        let mut locations = [0u32; 1024];
        let mut timestamps = [0u32; 1024];
        if len == 0 {
            return Ok(Self { pos, path: path.to_path_buf(), file, len, mem: Some(buf), locations, timestamps });
        }
        if len < HEADER_LEN as u64 {
            return Err(AnvilError::TruncatedHeader);
        }
        for (i, slot) in locations.iter_mut().enumerate() {
            *slot = be_u32_at(&buf, i * 4);
        }
        for (i, slot) in timestamps.iter_mut().enumerate() {
            *slot = be_u32_at(&buf, SECTOR_LEN + i * 4);
        }
        Ok(Self { pos, path: path.to_path_buf(), file, len, mem: Some(buf), locations, timestamps })
    }

    /// Upgrade an already-opened [`Region`] to buffered mode by reading its file into `buf`
    /// without reopening the path.
    pub fn into_buffered(mut self, mut buf: Vec<u8>) -> Result<Self> {
        if self.mem.is_some() {
            return Ok(self);
        }
        buf.clear();
        let hint = self.len as usize;
        if buf.capacity() < hint {
            buf.reserve(hint - buf.len());
        }
        (&self.file).seek(io::SeekFrom::Start(0))?;
        (&self.file).read_to_end(&mut buf)?;
        self.len = buf.len() as u64;
        self.mem = Some(buf);
        Ok(self)
    }

    /// Take back the buffer passed to [`Region::open_buffered`] (empty Vec otherwise).
    pub fn into_buffer(self) -> Vec<u8> {
        self.mem.unwrap_or_default()
    }

    pub fn pos(&self) -> RegionPos { self.pos }

    /// Local chunk coords 0..32.
    pub fn chunk_present(&self, lx: u32, lz: u32) -> bool {
        chunk_index(lx, lz).is_some_and(|i| entry_span(self.locations[i]).is_some())
    }

    /// Unix seconds of last save, 0 if absent.
    pub fn timestamp(&self, lx: u32, lz: u32) -> u32 {
        match chunk_index(lx, lz) {
            Some(i) if entry_span(self.locations[i]).is_some() => self.timestamps[i],
            _ => 0,
        }
    }

    pub fn timestamps(&self) -> &[u32; 1024] { &self.timestamps }

    /// Local coords of all present chunks, sorted by file offset (sequential disk order).
    pub fn read_all_present(&self) -> impl Iterator<Item = (u32, u32)> {
        let mut entries: Vec<(usize, u32, u32)> = (0..1024usize)
            .filter_map(|i| {
                entry_span(self.locations[i])
                    .map(|(sector, _)| (sector, (i % 32) as u32, (i / 32) as u32))
            })
            .collect();
        entries.sort_unstable();
        entries.into_iter().map(|(_, lx, lz)| (lx, lz))
    }

    /// Decompress the chunk at local coords into `out` (cleared first). Returns Ok(false) if the
    /// chunk is absent. `dec` holds reusable decompressor state.
    pub fn read_chunk(&self, lx: u32, lz: u32, dec: &mut Decompressor, out: &mut Vec<u8>) -> Result<bool> {
        let Some(idx) = chunk_index(lx, lz) else {
            out.clear();
            return Ok(false);
        };
        let Some((sector, count)) = entry_span(self.locations[idx]) else {
            out.clear();
            return Ok(false);
        };
        // Raw record bytes live in the decompressor's scratch buffer. Take it out so the
        // decompressor can be borrowed as well, and put it back on every path.
        // Note: `out` is intentionally NOT cleared before `read_record` so `inflate` can reuse
        // its already-initialized length without zero-filling tens of KiB on every chunk.
        let mut buf = std::mem::take(&mut dec.scratch);
        let result = self.read_record(lx, lz, sector, count, dec, &mut buf, out);
        dec.scratch = buf;
        if result.is_err() {
            out.clear();
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn read_record(
        &self,
        lx: u32,
        lz: u32,
        sector: usize,
        count: usize,
        dec: &mut Decompressor,
        buf: &mut Vec<u8>,
        out: &mut Vec<u8>,
    ) -> Result<bool> {
        let start = sector as u64 * SECTOR_LEN as u64;
        let span = count * SECTOR_LEN;
        let avail = self.len.saturating_sub(start);
        // Need the 4-byte length and the compression byte at minimum.
        if avail < 5 {
            return Err(AnvilError::OutOfBounds);
        }
        if let Some(mem) = &self.mem {
            // Buffered: slice the record straight out of memory.
            let rec = &mem[start as usize..];
            let len = u32::from_be_bytes([rec[0], rec[1], rec[2], rec[3]]) as usize;
            if len < 1 || len > span - 4 || 4 + len > rec.len() {
                return Err(AnvilError::OutOfBounds);
            }
            let comp = rec[4];
            if comp & 0x80 == 0 {
                dec.decompress(comp, &rec[5..4 + len], out)?;
                return Ok(true);
            }
            return self.read_external(lx, lz, comp & 0x7F, dec, buf, out);
        }
        // First read: up to one sector. It holds the length field and usually the whole record.
        let first = avail.min(SECTOR_LEN as u64) as usize;
        buf.clear();
        buf.resize(first, 0);
        read_exact_at(&self.file, buf, start).map_err(map_short_read)?;
        // `len` counts the compression byte, so the record is 4 + len bytes total.
        let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        if len < 1 || len > span - 4 {
            return Err(AnvilError::OutOfBounds);
        }
        let record_end = 4 + len;
        if record_end as u64 > avail {
            return Err(AnvilError::OutOfBounds);
        }
        if record_end > first {
            // Record spills into further sectors: one more positioned read for the rest.
            buf.resize(record_end, 0);
            read_exact_at(&self.file, &mut buf[first..], start + first as u64).map_err(map_short_read)?;
        }
        let comp = buf[4];

        if comp & 0x80 == 0 {
            dec.decompress(comp, &buf[5..record_end], out)?;
            return Ok(true);
        }

        self.read_external(lx, lz, comp & 0x7F, dec, buf, out)
    }

    /// External chunk: the whole `c.<cx>.<cz>.mcc` file is the compressed payload.
    fn read_external(&self, lx: u32, lz: u32, kind: u8, dec: &mut Decompressor, buf: &mut Vec<u8>, out: &mut Vec<u8>) -> Result<bool> {
        let cx = i64::from(self.pos.x) * 32 + i64::from(lx);
        let cz = i64::from(self.pos.z) * 32 + i64::from(lz);
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let ext_path = dir.join(format!("c.{cx}.{cz}.mcc"));
        buf.clear();
        File::open(&ext_path)?.read_to_end(buf)?;
        dec.decompress(kind, &buf[..], out)?;
        Ok(true)
    }
}

/// Reusable decompression state (zlib/gzip inflaters, scratch buffers). One per thread.
#[derive(Default)]
pub struct Decompressor {
    scratch: Vec<u8>,
    /// libdeflate state for zlib/gzip (whole-buffer inflate, ~1.5x faster than streaming zlib).
    deflate: Option<libdeflater::Decompressor>,
    /// Largest decompressed size seen so far, so inflate almost never retries.
    size_hint: usize,
}

impl Decompressor {
    pub fn new() -> Self { Self::default() }

    /// Decompress `data` with compression id `kind` (1..=4) into `out` (cleared first).
    pub fn decompress(&mut self, kind: u8, data: &[u8], out: &mut Vec<u8>) -> Result<()> {
        match kind {
            1 | 2 => self.inflate(kind, data, out),
            3 => {
                out.clear();
                out.extend_from_slice(data);
                Ok(())
            }
            4 => unframe_lz4(data, out),
            other => {
                out.clear();
                Err(AnvilError::UnsupportedCompression(other))
            }
        }
    }

    /// Whole-buffer zlib (kind 2) or gzip (kind 1) inflate with libdeflate. Reuses `out`'s
    /// already-initialized length to avoid zero-filling the whole buffer on every chunk, while
    /// starting at `size_hint` so decompression almost never overflows and retries.
    fn inflate(&mut self, kind: u8, data: &[u8], out: &mut Vec<u8>) -> Result<()> {
        const MAX_OUT: usize = 64 << 20;
        let dec = self.deflate.get_or_insert_with(libdeflater::Decompressor::new);
        let mut cap = self.size_hint.max(out.len()).max(data.len().saturating_mul(4)).clamp(64 << 10, MAX_OUT);
        loop {
            if out.len() < cap {
                out.resize(cap, 0);
            }
            let res = if kind == 2 {
                dec.zlib_decompress(data, &mut out[..cap])
            } else {
                dec.gzip_decompress(data, &mut out[..cap])
            };
            match res {
                Ok(n) => {
                    out.truncate(n);
                    self.size_hint = self.size_hint.max(n);
                    return Ok(());
                }
                Err(libdeflater::DecompressionError::InsufficientSpace) if cap < MAX_OUT => {
                    cap = (cap * 2).min(MAX_OUT);
                }
                Err(e) => {
                    out.clear();
                    return Err(AnvilError::Decompress(e.to_string()));
                }
            }
        }
    }
}

/// Undo lz4-java `LZ4BlockOutputStream` framing: repeated blocks, each with a 21-byte header
/// (`"LZ4Block"`, token, i32 LE compressed len, i32 LE decompressed len, i32 LE checksum).
/// A block with decompressed length 0 ends the stream. Checksums are not verified.
fn unframe_lz4(data: &[u8], out: &mut Vec<u8>) -> Result<()> {
    const MAGIC: &[u8; 8] = b"LZ4Block";
    const HEADER: usize = 21;
    out.clear();
    let mut pos = 0usize;
    while pos < data.len() {
        if data.len() - pos < HEADER {
            return Err(AnvilError::Decompress("truncated LZ4 block header".into()));
        }
        let hdr = &data[pos..pos + HEADER];
        if &hdr[..8] != MAGIC {
            return Err(AnvilError::Decompress("bad LZ4 block magic".into()));
        }
        let token = hdr[8];
        let clen = i32::from_le_bytes([hdr[9], hdr[10], hdr[11], hdr[12]]);
        let dlen = i32::from_le_bytes([hdr[13], hdr[14], hdr[15], hdr[16]]);
        pos += HEADER;
        if clen < 0 || dlen < 0 {
            return Err(AnvilError::Decompress("negative LZ4 block length".into()));
        }
        let (clen, dlen) = (clen as usize, dlen as usize);
        if dlen == 0 {
            break;
        }
        if dlen > MAX_LZ4_BLOCK {
            return Err(AnvilError::Decompress("LZ4 block too large".into()));
        }
        let body = pos
            .checked_add(clen)
            .and_then(|end| data.get(pos..end))
            .ok_or_else(|| AnvilError::Decompress("truncated LZ4 block".into()))?;
        pos += clen;
        match token & 0xF0 {
            0x10 => {
                if clen != dlen {
                    return Err(AnvilError::Decompress("raw LZ4 block length mismatch".into()));
                }
                out.extend_from_slice(body);
            }
            0x20 => {
                let start = out.len();
                out.resize(start + dlen, 0);
                let n = lz4_flex::block::decompress_into(body, &mut out[start..])
                    .map_err(|e| AnvilError::Decompress(e.to_string()))?;
                if n != dlen {
                    return Err(AnvilError::Decompress("LZ4 block size mismatch".into()));
                }
            }
            _ => return Err(AnvilError::Decompress("unknown LZ4 block method".into())),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::{GzEncoder, ZlibEncoder};
    use flate2::Compression;
    use std::fs;
    use std::io::Write;

    /// Unique scratch directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("vibemap-anvil-{}-{}", std::process::id(), name));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path { &self.0 }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn zlib_bytes(data: &[u8]) -> Vec<u8> {
        let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    fn gzip_bytes(data: &[u8]) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    fn push_lz4_block(out: &mut Vec<u8>, token: u8, body: &[u8], dlen: usize) {
        out.extend_from_slice(b"LZ4Block");
        out.push(token);
        out.extend_from_slice(&(body.len() as i32).to_le_bytes());
        out.extend_from_slice(&(dlen as i32).to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(body);
    }

    /// lz4-java style framing: compressed blocks, raw fallback when not smaller, end marker.
    fn lz4_frame(data: &[u8], block_size: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for chunk in data.chunks(block_size) {
            let comp = lz4_flex::block::compress(chunk);
            if comp.len() < chunk.len() {
                push_lz4_block(&mut out, 0x20 | 10, &comp, chunk.len());
            } else {
                push_lz4_block(&mut out, 0x10 | 10, chunk, chunk.len());
            }
        }
        push_lz4_block(&mut out, 0x10 | 10, &[], 0);
        out
    }

    /// Record = compression byte followed by payload. The length field is the record length.
    fn record(comp: u8, payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(payload.len() + 1);
        v.push(comp);
        v.extend_from_slice(payload);
        v
    }

    /// Build a region file from `(lx, lz, timestamp, record)` entries, sectors allocated in order.
    fn build_region(entries: &[(u32, u32, u32, Vec<u8>)]) -> Vec<u8> {
        let mut header = vec![0u8; HEADER_LEN];
        let mut body = Vec::new();
        let mut next_sector = 2u32;
        for (lx, lz, ts, rec) in entries {
            let total = 4 + rec.len();
            let sectors = total.div_ceil(SECTOR_LEN);
            let idx = (lx + lz * 32) as usize;
            let entry = (next_sector << 8) | sectors as u32;
            header[idx * 4..idx * 4 + 4].copy_from_slice(&entry.to_be_bytes());
            header[SECTOR_LEN + idx * 4..SECTOR_LEN + idx * 4 + 4].copy_from_slice(&ts.to_be_bytes());
            body.extend_from_slice(&(rec.len() as u32).to_be_bytes());
            body.extend_from_slice(rec);
            body.resize(body.len() + sectors * SECTOR_LEN - total, 0);
            next_sector += sectors as u32;
        }
        header.extend_from_slice(&body);
        header
    }

    /// Header with explicit `(chunk index, location entry)` pairs plus an arbitrary body.
    fn raw_region(locs: &[(usize, u32)], body: &[u8]) -> Vec<u8> {
        let mut header = vec![0u8; HEADER_LEN];
        for &(idx, entry) in locs {
            header[idx * 4..idx * 4 + 4].copy_from_slice(&entry.to_be_bytes());
        }
        header.extend_from_slice(body);
        header
    }

    fn pad_sector(mut v: Vec<u8>) -> Vec<u8> {
        let n = v.len().div_ceil(SECTOR_LEN).max(1) * SECTOR_LEN;
        v.resize(n, 0);
        v
    }

    fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, bytes).unwrap();
        p
    }

    fn pseudo_random(len: usize, mut seed: u32) -> Vec<u8> {
        (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (seed >> 16) as u8
            })
            .collect()
    }

    #[test]
    fn region_is_sync() {
        fn assert_sync<T: Sync + Send>() {}
        assert_sync::<Region>();
    }

    #[test]
    fn region_name_parsing() {
        assert_eq!(RegionPos::from_file_name("r.0.0.mca").unwrap(), RegionPos { x: 0, z: 0 });
        assert_eq!(RegionPos::from_file_name("r.-1.-3.mca").unwrap(), RegionPos { x: -1, z: -3 });
        assert_eq!(RegionPos::from_file_name("r.12.-400.mca").unwrap(), RegionPos { x: 12, z: -400 });
        assert_eq!(RegionPos { x: -1, z: 2 }.file_name(), "r.-1.2.mca");
        for bad in [
            "", "r.1.2.mcc", "r.1.mca", "x.1.2.mca", "r.1.2.3.mca", "r..2.mca", "r.+1.2.mca",
            "r.1.2.mca.bak", "r.-.2.mca", "r.1.2.mca ", "r.a.b.mca", "r.1.2.mca.mca",
            "r.99999999999.0.mca",
        ] {
            assert!(matches!(RegionPos::from_file_name(bad), Err(AnvilError::BadName)), "{bad:?}");
        }
    }

    #[test]
    fn list_regions_filters_names() {
        let dir = TempDir::new("list");
        for name in ["r.0.0.mca", "r.-1.3.mca", "notes.txt", "r.a.b.mca", "r.1.2.mcu", "r.5.6.mca.tmp"] {
            write_file(dir.path(), name, b"");
        }
        let mut found: Vec<RegionPos> = list_regions(dir.path()).unwrap().into_iter().map(|(p, _)| p).collect();
        found.sort();
        assert_eq!(found, vec![RegionPos { x: -1, z: 3 }, RegionPos { x: 0, z: 0 }]);
        assert!(matches!(list_regions(&dir.path().join("missing")), Err(AnvilError::Io(_))));
    }

    #[test]
    fn round_trip_all_compression_kinds_and_external() {
        let dir = TempDir::new("kinds");
        let a = b"zlib chunk data ".repeat(200);
        let b = b"gzip chunk data ".repeat(300);
        let c = b"uncompressed".to_vec();
        let d: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
        let e = b"external chunk".repeat(50);

        let entries = vec![
            (0, 0, 1000, record(2, &zlib_bytes(&a))),
            (1, 0, 2000, record(1, &gzip_bytes(&b))),
            (2, 0, 3000, record(3, &c)),
            (3, 0, 4000, record(4, &lz4_frame(&d, 10_000))),
            // External: payload lives in c.4.5.mcc (region 0,0 so absolute == local).
            (4, 5, 5000, record(0x82, &[])),
        ];
        let region_bytes = build_region(&entries);
        let region_path = write_file(dir.path(), "r.0.0.mca", &region_bytes);
        write_file(dir.path(), "c.4.5.mcc", &zlib_bytes(&e));

        let region = Region::open(&region_path).unwrap();
        assert_eq!(region.pos(), RegionPos { x: 0, z: 0 });
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        let expected: [(u32, u32, &[u8]); 5] =
            [(0, 0, &a), (1, 0, &b), (2, 0, &c), (3, 0, &d), (4, 5, &e)];
        for (lx, lz, data) in expected {
            assert!(region.chunk_present(lx, lz));
            assert!(region.read_chunk(lx, lz, &mut dec, &mut out).unwrap());
            assert_eq!(out.as_slice(), data, "chunk ({lx},{lz})");
        }
        assert_eq!(region.timestamp(0, 0), 1000);
        assert_eq!(region.timestamp(1, 0), 2000);
        assert_eq!(region.timestamp(2, 0), 3000);
        assert_eq!(region.timestamp(3, 0), 4000);
        assert_eq!(region.timestamp(4, 5), 5000);
        assert_eq!(region.timestamps()[0], 1000);
        assert_eq!(region.timestamps()[4 + 5 * 32], 5000);
    }

    #[test]
    fn read_all_present_is_in_file_order() {
        let dir = TempDir::new("present-order");
        // Written in an order different from the index order; sectors follow write order.
        let entries = vec![
            (31, 31, 1, record(3, b"a")),
            (0, 0, 2, record(3, b"b")),
            (5, 2, 3, record(3, b"c")),
        ];
        let path = write_file(dir.path(), "r.0.0.mca", &build_region(&entries));
        let region = Region::open(&path).unwrap();
        let order: Vec<(u32, u32)> = region.read_all_present().collect();
        assert_eq!(order, vec![(31, 31), (0, 0), (5, 2)]);

        let empty = write_file(dir.path(), "r.1.0.mca", b"");
        assert_eq!(Region::open(&empty).unwrap().read_all_present().count(), 0);
    }

    #[test]
    fn concurrent_reads_on_one_region() {
        let dir = TempDir::new("concurrent");
        let entries: Vec<(u32, u32, u32, Vec<u8>)> = (0..32u32)
            .map(|lz| {
                let payload = format!("chunk-{lz}-").repeat(1000);
                (lz, lz, lz, record(3, payload.as_bytes()))
            })
            .collect();
        let path = write_file(dir.path(), "r.0.0.mca", &build_region(&entries));
        let region = Region::open(&path).unwrap();
        std::thread::scope(|s| {
            for t in 0..4u32 {
                let region = &region;
                s.spawn(move || {
                    let mut dec = Decompressor::new();
                    let mut out = Vec::new();
                    for round in 0..50u32 {
                        let lz = (round * 7 + t * 11) % 32;
                        assert!(region.read_chunk(lz, lz, &mut dec, &mut out).unwrap());
                        assert_eq!(out, format!("chunk-{lz}-").repeat(1000).as_bytes());
                    }
                });
            }
        });
    }

    #[test]
    fn file_shrunk_after_open_is_out_of_bounds() {
        let dir = TempDir::new("shrink");
        let entries = vec![(0, 0, 1, record(3, &[9u8; 3000]))];
        let path = write_file(dir.path(), "r.0.0.mca", &build_region(&entries));
        let region = Region::open(&path).unwrap();
        let mut dec = Decompressor::new();
        let mut out = Vec::new();

        // Cut the file mid-record: the first read succeeds, the record read hits EOF.
        let f = fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_len(8192 + 100).unwrap();
        drop(f);
        assert!(matches!(region.read_chunk(0, 0, &mut dec, &mut out), Err(AnvilError::OutOfBounds)));

        // Cut to just the header: nothing left to read.
        let f = fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_len(8192).unwrap();
        drop(f);
        assert!(matches!(region.read_chunk(0, 0, &mut dec, &mut out), Err(AnvilError::OutOfBounds)));
    }

    #[test]
    fn unpadded_final_sector_reads() {
        let dir = TempDir::new("unpadded");
        // Record is 104 bytes and ends exactly at end of file, with no sector padding.
        let mut body = 100u32.to_be_bytes().to_vec();
        body.push(3);
        body.extend_from_slice(&[7u8; 99]);
        let path = write_file(dir.path(), "r.0.0.mca", &raw_region(&[(0, (2 << 8) | 1)], &body));
        let region = Region::open(&path).unwrap();
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        assert!(region.read_chunk(0, 0, &mut dec, &mut out).unwrap());
        assert_eq!(out, vec![7u8; 99]);
    }

    #[test]
    fn absent_chunks_and_out_of_range_coords() {
        let dir = TempDir::new("absent");
        let bytes = build_region(&[(5, 6, 777, record(3, b"hello"))]);
        let path = write_file(dir.path(), "r.0.0.mca", &bytes);
        let region = Region::open(&path).unwrap();
        let mut dec = Decompressor::new();
        let mut out = vec![1, 2, 3];

        assert!(!region.chunk_present(0, 0));
        assert_eq!(region.timestamp(0, 0), 0);
        assert!(!region.read_chunk(0, 0, &mut dec, &mut out).unwrap());
        assert!(out.is_empty());

        assert!(!region.chunk_present(32, 0));
        assert_eq!(region.timestamp(0, 32), 0);
        assert!(!region.read_chunk(40, 1, &mut dec, &mut out).unwrap());

        assert!(region.chunk_present(5, 6));
        assert_eq!(region.timestamp(5, 6), 777);
        assert!(region.read_chunk(5, 6, &mut dec, &mut out).unwrap());
        assert_eq!(out, b"hello");
    }

    #[test]
    fn header_offsets_inside_header_are_absent() {
        let dir = TempDir::new("header-offsets");
        // Sector 0 and 1 entries with a non-zero count must still read as absent.
        let bytes = raw_region(&[(0, 1), (1, (1 << 8) | 1)], &[]);
        let path = write_file(dir.path(), "r.0.0.mca", &bytes);
        let region = Region::open(&path).unwrap();
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        assert!(!region.chunk_present(0, 0));
        assert!(!region.chunk_present(1, 0));
        assert!(!region.read_chunk(0, 0, &mut dec, &mut out).unwrap());
        assert!(!region.read_chunk(1, 0, &mut dec, &mut out).unwrap());
    }

    #[test]
    fn truncated_record_is_error() {
        let dir = TempDir::new("truncated");
        // Length claims 5000 bytes but the entry only reserves one sector.
        let mut body = 5000u32.to_be_bytes().to_vec();
        body.push(3);
        body.extend_from_slice(&[0u8; 10]);
        let bytes = raw_region(&[(0, (2 << 8) | 1)], &pad_sector(body));
        let path = write_file(dir.path(), "r.0.0.mca", &bytes);
        let region = Region::open(&path).unwrap();
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        assert!(matches!(region.read_chunk(0, 0, &mut dec, &mut out), Err(AnvilError::OutOfBounds)));

        // Record fits its sectors but runs past the end of the file.
        let mut body = 4000u32.to_be_bytes().to_vec();
        body.push(3);
        body.extend_from_slice(&[0u8; 100]);
        let bytes = raw_region(&[(0, (2 << 8) | 3)], &body);
        let path = write_file(dir.path(), "r.1.0.mca", &bytes);
        let region = Region::open(&path).unwrap();
        assert!(matches!(region.read_chunk(0, 0, &mut dec, &mut out), Err(AnvilError::OutOfBounds)));
    }

    #[test]
    fn zero_length_record_is_error() {
        let dir = TempDir::new("zero-len");
        let bytes = raw_region(&[(0, (2 << 8) | 1)], &pad_sector(vec![0, 0, 0, 0, 3]));
        let path = write_file(dir.path(), "r.0.0.mca", &bytes);
        let region = Region::open(&path).unwrap();
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        assert!(matches!(region.read_chunk(0, 0, &mut dec, &mut out), Err(AnvilError::OutOfBounds)));
    }

    #[test]
    fn out_of_bounds_offset_is_error() {
        let dir = TempDir::new("oob");
        // Sector 1000 in a two-sector file.
        let bytes = raw_region(&[(0, (1000 << 8) | 1), (1, (2 << 8) | 1)], &[]);
        let path = write_file(dir.path(), "r.0.0.mca", &bytes);
        let region = Region::open(&path).unwrap();
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        assert!(region.chunk_present(0, 0));
        assert!(matches!(region.read_chunk(0, 0, &mut dec, &mut out), Err(AnvilError::OutOfBounds)));
        // Offset exactly at end of file, no room for the length field.
        assert!(matches!(region.read_chunk(1, 0, &mut dec, &mut out), Err(AnvilError::OutOfBounds)));
    }

    #[test]
    fn zero_byte_file_has_no_chunks() {
        let dir = TempDir::new("empty");
        let path = write_file(dir.path(), "r.2.3.mca", b"");
        let region = Region::open(&path).unwrap();
        assert_eq!(region.pos(), RegionPos { x: 2, z: 3 });
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        assert!(!region.chunk_present(0, 0));
        assert!(!region.chunk_present(31, 31));
        assert_eq!(region.timestamp(10, 10), 0);
        assert!(region.timestamps().iter().all(|&t| t == 0));
        assert!(!region.read_chunk(10, 10, &mut dec, &mut out).unwrap());
    }

    #[test]
    fn short_file_is_truncated_header() {
        let dir = TempDir::new("short");
        let path = write_file(dir.path(), "r.0.0.mca", &[0u8; 100]);
        assert!(matches!(Region::open(&path), Err(AnvilError::TruncatedHeader)));
        let path = write_file(dir.path(), "r.0.1.mca", &[0u8; HEADER_LEN - 1]);
        assert!(matches!(Region::open(&path), Err(AnvilError::TruncatedHeader)));
    }

    #[test]
    fn bad_file_name_rejected_on_open() {
        let dir = TempDir::new("badname");
        let path = write_file(dir.path(), "chunk.0.0.mca", &[0u8; HEADER_LEN]);
        assert!(matches!(Region::open(&path), Err(AnvilError::BadName)));
    }

    #[test]
    fn negative_region_coords_external_name() {
        let dir = TempDir::new("negative");
        // Region (-1, -2): local (0, 1) is absolute chunk (-32, -63).
        let bytes = build_region(&[(0, 1, 42, record(0x82, &[]))]);
        let path = write_file(dir.path(), "r.-1.-2.mca", &bytes);
        write_file(dir.path(), "c.-32.-63.mcc", &zlib_bytes(b"negative coords"));
        let region = Region::open(&path).unwrap();
        assert_eq!(region.pos(), RegionPos { x: -1, z: -2 });
        assert_eq!(region.pos().file_name(), "r.-1.-2.mca");
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        assert!(region.read_chunk(0, 1, &mut dec, &mut out).unwrap());
        assert_eq!(out, b"negative coords");
        assert_eq!(region.timestamp(0, 1), 42);
    }

    #[test]
    fn missing_external_file_is_io_error() {
        let dir = TempDir::new("missing-mcc");
        let bytes = build_region(&[(0, 0, 1, record(0x82, &[]))]);
        let path = write_file(dir.path(), "r.0.0.mca", &bytes);
        let region = Region::open(&path).unwrap();
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        assert!(matches!(region.read_chunk(0, 0, &mut dec, &mut out), Err(AnvilError::Io(_))));
    }

    #[test]
    fn unsupported_and_corrupt_data() {
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        for kind in [0u8, 5, 127, 255] {
            assert!(matches!(
                dec.decompress(kind, b"abc", &mut out),
                Err(AnvilError::UnsupportedCompression(k)) if k == kind
            ));
        }
        assert!(matches!(dec.decompress(2, b"not zlib data!!", &mut out), Err(AnvilError::Decompress(_))));
        assert!(matches!(dec.decompress(1, b"not gzip", &mut out), Err(AnvilError::Decompress(_))));
        assert!(matches!(dec.decompress(4, b"NotLZ4Block_xxxxxxxxxxxxxx", &mut out), Err(AnvilError::Decompress(_))));

        let z = zlib_bytes(&pseudo_random(5000, 7));
        assert!(matches!(dec.decompress(2, &z[..z.len() / 2], &mut out), Err(AnvilError::Decompress(_))));
        let g = gzip_bytes(&pseudo_random(5000, 9));
        assert!(matches!(dec.decompress(1, &g[..g.len() / 2], &mut out), Err(AnvilError::Decompress(_))));

        let frame = lz4_frame(&vec![b'q'; 5000], 1000);
        assert!(matches!(dec.decompress(4, &frame[..frame.len() - 30], &mut out), Err(AnvilError::Decompress(_))));
    }

    #[test]
    fn zlib_output_grows_beyond_initial_reservation() {
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        let big = vec![7u8; 1 << 20];
        let z = zlib_bytes(&big);
        assert!(z.len() * 4 < big.len());
        dec.decompress(2, &z, &mut out).unwrap();
        assert_eq!(out, big);

        // Reuse the same inflater for a second, unrelated stream.
        let small = b"second stream".to_vec();
        dec.decompress(2, &zlib_bytes(&small), &mut out).unwrap();
        assert_eq!(out, small);
    }

    #[test]
    fn gzip_and_none_direct() {
        let mut dec = Decompressor::new();
        let mut out = vec![9u8; 4];
        let data = pseudo_random(10_000, 3);
        dec.decompress(1, &gzip_bytes(&data), &mut out).unwrap();
        assert_eq!(out, data);
        dec.decompress(3, &data, &mut out).unwrap();
        assert_eq!(out, data);
        dec.decompress(3, &[], &mut out).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn lz4_multi_block_with_raw_block() {
        let mut dec = Decompressor::new();
        let mut out = Vec::new();

        let mut expected = b"abcabcabc".repeat(400);
        let raw = pseudo_random(300, 11);
        expected.extend_from_slice(&raw);
        expected.extend_from_slice(&b"tail-block-data".repeat(10));

        let mut frame = Vec::new();
        let comp = lz4_flex::block::compress(&expected[..3600]);
        push_lz4_block(&mut frame, 0x20 | 10, &comp, 3600);
        push_lz4_block(&mut frame, 0x10 | 10, &raw, raw.len());
        let tail = &expected[3600 + raw.len()..];
        let tail_comp = lz4_flex::block::compress(tail);
        push_lz4_block(&mut frame, 0x20 | 9, &tail_comp, tail.len());
        push_lz4_block(&mut frame, 0x10 | 10, &[], 0);
        // Anything after the end marker is ignored.
        frame.extend_from_slice(b"garbage after end");

        dec.decompress(4, &frame, &mut out).unwrap();
        assert_eq!(out, expected);

        dec.decompress(4, &lz4_frame(&expected, 512), &mut out).unwrap();
        assert_eq!(out, expected);
    }

    #[test]
    fn lz4_block_length_mismatch_is_error() {
        let mut dec = Decompressor::new();
        let mut out = Vec::new();
        // Raw block whose declared decompressed length differs from the compressed length.
        let mut frame = Vec::new();
        push_lz4_block(&mut frame, 0x10 | 10, b"12345", 9);
        assert!(matches!(dec.decompress(4, &frame, &mut out), Err(AnvilError::Decompress(_))));
        // Negative compressed length, with a full 21-byte header and a body present.
        let mut frame = b"LZ4Block".to_vec();
        frame.push(0x10);
        frame.extend_from_slice(&(-1i32).to_le_bytes());
        frame.extend_from_slice(&4i32.to_le_bytes());
        frame.extend_from_slice(&0i32.to_le_bytes());
        frame.extend_from_slice(b"abcd");
        assert!(matches!(dec.decompress(4, &frame, &mut out), Err(AnvilError::Decompress(_))));
        // Unknown block method.
        let mut frame = Vec::new();
        push_lz4_block(&mut frame, 0x30, b"abcd", 4);
        assert!(matches!(dec.decompress(4, &frame, &mut out), Err(AnvilError::Decompress(_))));
    }

    #[test]
    fn buffered_reads_match_positioned_reads() {
        let dir = TempDir::new("buffered");
        let payloads: Vec<Vec<u8>> = (0..5).map(|i| vec![i as u8; 3000 + i * 5000]).collect();
        let entries: Vec<_> =
            payloads.iter().enumerate().map(|(i, p)| (i as u32, 0u32, 1u32, record(2, &zlib_bytes(p)))).collect();
        let path = dir.path().join("r.0.0.mca");
        std::fs::write(&path, build_region(&entries)).unwrap();
        let positioned = Region::open(&path).unwrap();
        let buffered = Region::open_buffered(&path, Vec::new()).unwrap();
        let mut dec = Decompressor::new();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for (i, p) in payloads.iter().enumerate() {
            assert!(positioned.read_chunk(i as u32, 0, &mut dec, &mut a).unwrap());
            assert!(buffered.read_chunk(i as u32, 0, &mut dec, &mut b).unwrap());
            assert_eq!(&a, p);
            assert_eq!(&b, p);
        }
    }
}
