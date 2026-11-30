//! Per-world render state: last-rendered chunk timestamps per region.
//!
//! File `<out>/state/<world>.bin`:
//!   magic `b"VMS1"`, u32 LE region count, then per region: i32 LE region x, i32 LE region z,
//!   1024 × u32 LE timestamps. Chunk index inside a region is `lz * 32 + lx`, as in the anvil header.

use std::collections::HashMap;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use vibemap_anvil::Region;

pub const MAGIC: &[u8; 4] = b"VMS1";
/// Timestamps of the 1024 chunks of one region.
pub type Stamps = [u32; 1024];
const RECORD_LEN: usize = 8 + 4 * 1024;

#[derive(Debug)]
pub struct RenderState {
    path: PathBuf,
    regions: HashMap<(i32, i32), Box<Stamps>>,
    dirty: bool,
}

impl RenderState {
    /// A state with no regions, saved to `path` on [`RenderState::save`].
    pub fn empty(path: PathBuf) -> Self {
        Self { path, regions: HashMap::new(), dirty: false }
    }

    /// `<out>/state/<world>.bin`.
    pub fn state_path(out_dir: &Path, world: &str) -> PathBuf {
        out_dir.join("state").join(format!("{world}.bin"))
    }

    /// Load from `path`. A missing file yields an empty state; a corrupt file is an error.
    pub fn load(path: PathBuf) -> io::Result<Self> {
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::empty(path)),
            Err(e) => return Err(e),
        };
        let regions = decode(&bytes)?;
        Ok(Self { path, regions, dirty: false })
    }

    /// Like [`RenderState::load`], but a corrupt file is logged and replaced by an empty state.
    pub fn load_or_empty(path: PathBuf) -> Self {
        match Self::load(path.clone()) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "render state unreadable, starting empty");
                Self::empty(path)
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn region_count(&self) -> usize {
        self.regions.len()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn stored(&self, pos: (i32, i32)) -> Option<&Stamps> {
        self.regions.get(&pos).map(|b| &**b)
    }

    /// A copy of the stored stamps for `pos`, or all zeros if the region is unknown.
    pub fn stored_or_zero(&self, pos: (i32, i32)) -> Box<Stamps> {
        match self.stored(pos) {
            Some(s) => Box::new(*s),
            None => Box::new([0u32; 1024]),
        }
    }

    /// Local coords of chunks that need rendering: present chunks whose header timestamp differs
    /// from the stored one, plus chunks stored as rendered that are now absent (deleted).
    pub fn stale_chunks(&self, region: &Region) -> Vec<(u32, u32)> {
        let pos = region.pos();
        let stored = self.regions.get(&(pos.x, pos.z));
        let mut out = Vec::new();
        for lz in 0..32u32 {
            for lx in 0..32u32 {
                let i = (lz * 32 + lx) as usize;
                let known = stored.map(|s| s[i]);
                let stale = if region.chunk_present(lx, lz) {
                    known != Some(region.timestamp(lx, lz))
                } else {
                    matches!(known, Some(v) if v != 0)
                };
                if stale {
                    out.push((lx, lz));
                }
            }
        }
        out
    }

    /// Record the rendered timestamps of a region. Marks the state dirty only on change.
    pub fn mark(&mut self, pos: (i32, i32), stamps: &Stamps) {
        match self.regions.get_mut(&pos) {
            Some(slot) => {
                if **slot != *stamps {
                    **slot = *stamps;
                    self.dirty = true;
                }
            }
            None => {
                self.regions.insert(pos, Box::new(*stamps));
                self.dirty = true;
            }
        }
    }

    /// Atomically write the state if it changed since the last save.
    pub fn save(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        write_atomic(&self.path, &self.encode())?;
        self.dirty = false;
        Ok(())
    }

    /// Serialise in the documented format, regions sorted by position.
    pub fn encode(&self) -> Vec<u8> {
        let mut keys: Vec<(i32, i32)> = self.regions.keys().copied().collect();
        keys.sort_unstable();
        let mut out = Vec::with_capacity(8 + keys.len() * RECORD_LEN);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
        for key in keys {
            out.extend_from_slice(&key.0.to_le_bytes());
            out.extend_from_slice(&key.1.to_le_bytes());
            for v in self.regions[&key].iter() {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, msg.to_owned())
}

fn decode(bytes: &[u8]) -> io::Result<HashMap<(i32, i32), Box<Stamps>>> {
    if bytes.len() < 8 || &bytes[..4] != MAGIC {
        return Err(invalid("bad render state magic"));
    }
    let count = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let expected = count
        .checked_mul(RECORD_LEN)
        .and_then(|n| n.checked_add(8))
        .ok_or_else(|| invalid("render state count overflow"))?;
    if bytes.len() != expected {
        return Err(invalid("render state length mismatch"));
    }
    let mut map = HashMap::with_capacity(count);
    // Length was checked above, so there is no remainder.
    let (records, _) = bytes[8..].as_chunks::<RECORD_LEN>();
    for rec in records {
        let x = i32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]);
        let z = i32::from_le_bytes([rec[4], rec[5], rec[6], rec[7]]);
        let mut stamps = Box::new([0u32; 1024]);
        let (words, _) = rec[8..].as_chunks::<4>();
        for (slot, w) in stamps.iter_mut().zip(words) {
            *slot = u32::from_le_bytes(*w);
        }
        if map.insert((x, z), stamps).is_some() {
            return Err(invalid("duplicate region in render state"));
        }
    }
    Ok(map)
}

/// Write `<path>.tmp`, then rename over `path`. Windows cannot rename onto an existing file in
/// some cases, so on failure the target is removed and the rename retried once.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let mut tmp_os = path.as_os_str().to_owned();
    tmp_os.push(".tmp");
    let tmp = PathBuf::from(tmp_os);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if fs::rename(&tmp, path).is_err() {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        }
        if let Err(e) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{RawChunk, TempDir, write_region};

    fn stamps_with(pairs: &[(usize, u32)]) -> Box<Stamps> {
        let mut s = Box::new([0u32; 1024]);
        for &(i, v) in pairs {
            s[i] = v;
        }
        s
    }

    #[test]
    fn round_trip_through_disk() {
        let t = TempDir::new("state-rt");
        let path = RenderState::state_path(t.path(), "world");
        let mut st = RenderState::empty(path.clone());
        st.mark((0, 0), &stamps_with(&[(0, 5), (1023, 9)]));
        st.mark((-3, 4), &stamps_with(&[(7, 100)]));
        assert!(st.is_dirty());
        st.save().unwrap();
        assert!(!st.is_dirty());
        assert!(path.exists());
        assert!(!path.with_extension("bin.tmp").exists());

        let back = RenderState::load(path).unwrap();
        assert_eq!(back.region_count(), 2);
        assert_eq!(back.stored((0, 0)).unwrap()[1023], 9);
        assert_eq!(back.stored((-3, 4)).unwrap()[7], 100);
        assert!(back.stored((1, 1)).is_none());
    }

    #[test]
    fn save_without_changes_is_a_noop_and_missing_file_is_empty() {
        let t = TempDir::new("state-noop");
        let path = RenderState::state_path(t.path(), "w");
        let mut st = RenderState::load(path.clone()).unwrap();
        assert_eq!(st.region_count(), 0);
        st.save().unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn mark_with_identical_stamps_stays_clean() {
        let t = TempDir::new("state-clean");
        let mut st = RenderState::empty(RenderState::state_path(t.path(), "w"));
        let s = stamps_with(&[(3, 3)]);
        st.mark((1, 1), &s);
        st.save().unwrap();
        st.mark((1, 1), &s);
        assert!(!st.is_dirty());
        st.mark((1, 1), &stamps_with(&[(3, 4)]));
        assert!(st.is_dirty());
    }

    #[test]
    fn decode_rejects_malformed_files() {
        let t = TempDir::new("state-bad");
        let path = t.path().join("bad.bin");
        let cases: Vec<Vec<u8>> = vec![
            b"VMS".to_vec(),
            b"XXXX\0\0\0\0".to_vec(),
            [MAGIC.as_slice(), &1u32.to_le_bytes()].concat(),
            [MAGIC.as_slice(), &u32::MAX.to_le_bytes()].concat(),
        ];
        for bytes in cases {
            fs::write(&path, &bytes).unwrap();
            assert!(RenderState::load(path.clone()).is_err(), "accepted {bytes:?}");
            assert_eq!(RenderState::load_or_empty(path.clone()).region_count(), 0);
        }
    }

    #[test]
    fn stale_detection_against_region_header() {
        let t = TempDir::new("state-stale");
        let dir = t.path().join("region");
        let raw = |lx, lz, ts| RawChunk { lx, lz, ts, data: vec![1, 2, 3] };
        let path = write_region(&dir, 0, 0, &[raw(0, 0, 5), raw(1, 0, 7)]);
        let region = Region::open(&path).unwrap();

        let mut st = RenderState::empty(RenderState::state_path(t.path(), "w"));
        assert_eq!(st.stale_chunks(&region), vec![(0, 0), (1, 0)]);

        st.mark((0, 0), &stamps_with(&[(0, 5), (1, 7)]));
        assert!(st.stale_chunks(&region).is_empty());

        // (0,0) advanced, (1,0) deleted since the last render.
        let path = write_region(&dir, 0, 0, &[raw(0, 0, 6)]);
        let region = Region::open(&path).unwrap();
        assert_eq!(st.stale_chunks(&region), vec![(0, 0), (1, 0)]);
    }

    #[test]
    fn negative_region_coords_are_keyed_correctly() {
        let t = TempDir::new("state-neg");
        let dir = t.path().join("region");
        let path = write_region(&dir, -2, -1, &[RawChunk { lx: 31, lz: 31, ts: 42, data: vec![0] }]);
        let region = Region::open(&path).unwrap();
        let mut st = RenderState::empty(RenderState::state_path(t.path(), "w"));
        st.mark((-2, -1), &stamps_with(&[(1023, 42)]));
        assert!(st.stale_chunks(&region).is_empty());
    }
}
