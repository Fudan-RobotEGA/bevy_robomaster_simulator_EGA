use memmap2::Mmap;
use std::fs::File;
use std::io;
use std::path::Path;

pub const CHANNEL_SIZE: usize = 1_250_000;
const HEADER: usize = 160;
pub const CHANNEL_NAME: &str = "egaim_tracker_planner_v1";

pub struct Overlay {
    pub kind: u32,
    pub points: [[f32; 2]; 4],
}

pub struct Packet {
    pub session: u64,
    pub sequence: u64,
    pub frame: u64,
    pub capture_ns: u64,
    pub plan_ns: u64,
    pub width: u32,
    pub height: u32,
    pub detection_count: u32,
    pub branch: u32,
    pub tracker_state: u32,
    pub control: bool,
    pub fire: bool,
    pub angles: [Option<f32>; 6],
    pub horizon: Vec<[f32; 4]>,
    pub overlays: Vec<Overlay>,
    pub rgb: Vec<u8>,
}

impl Packet {
    fn decode(bytes: &[u8], last: Option<(u64, u64)>) -> Option<Self> {
        let b = bytes.get(..HEADER)?;
        let u32_at = |n| u32::from_le_bytes(b[n..n + 4].try_into().unwrap());
        let u64_at = |n| u64::from_le_bytes(b[n..n + 8].try_into().unwrap());
        if &b[..8] != b"EGAVIS01" || u32_at(8) != 1 || u32_at(12) != HEADER as u32 {
            return None;
        }
        let (session, sequence) = (u64_at(24), u64_at(32));
        if session == 0 || sequence == 0 || last.is_some_and(|(s, n)| s == session && n >= sequence) {
            return None;
        }
        let frame = u64_at(40);
        let (width, height) = (u32_at(84), u32_at(88));
        let (n_overlays, n_horizon) = (u32_at(96) as usize, u32_at(100) as usize);
        let (branch, tracker_state) = (u32_at(104), u32_at(108));
        let flags = u32_at(20);
        let matched = flags & 16 != 0;
        let control = flags & 2 != 0;
        if !(1..=640).contains(&width) || !(1..=640).contains(&height)
            || frame == 0 || u64_at(48) == 0 || u64_at(56) < u64_at(48)
            || n_overlays > 37 || n_horizon != if control { 50 } else { 0 }
            || branch > 3 || tracker_state > 4 || (matched && u64_at(136) != frame)
            || (!matched && (control || branch != 0)) || (flags & 4 != 0 && !control)
        {
            return None;
        }
        let image_offset = HEADER + 36 * n_overlays + 16 * n_horizon;
        let total = image_offset + 3 * width as usize * height as usize;
        if total != u32_at(16) as usize || total > CHANNEL_SIZE || bytes.len() < total {
            return None;
        }
        let mut overlays = Vec::with_capacity(n_overlays);
        for raw in bytes[HEADER..HEADER + 36 * n_overlays].chunks_exact(36) {
            let kind = u32::from_le_bytes(raw[..4].try_into().ok()?);
            if !(1..=3).contains(&kind) || (kind != 1 && !matched) || (kind == 3 && !control) {
                return None;
            }
            let points: [[f32; 2]; 4] = std::array::from_fn(|i| {
                std::array::from_fn(|j| read_float(raw, 4 + 8 * i + 4 * j))
            });
            if points.iter().flatten().all(|v| v.is_finite() && v.abs() <= 8.0) {
                overlays.push(Overlay { kind, points });
            }
        }
        let horizon = bytes[HEADER + 36 * n_overlays..image_offset]
            .chunks_exact(16)
            .map(|raw| std::array::from_fn(|i| read_float(raw, 4 * i)))
            .collect();
        let angles = std::array::from_fn(|i| {
            let value = read_float(b, 112 + i * 4);
            let valid = if i < 2 { flags & 1 != 0 } else { control };
            (valid && value.is_finite()).then_some(value.to_degrees())
        });
        Some(Self {
            session, sequence, frame, capture_ns: u64_at(48), plan_ns: u64_at(56), width, height,
            detection_count: u32_at(92), branch, tracker_state, control, fire: flags & 4 != 0,
            angles, horizon, overlays, rgb: bytes[image_offset..total].to_vec(),
        })
    }
}

fn read_float(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

// Map the current inode read-only. The writer installs a fresh inode on restart
// and never truncates a published mapping. The file lock covers the entire copy.
pub fn poll(path: &Path, last: Option<(u64, u64)>) -> io::Result<Option<Packet>> {
    let file = File::open(path)?;
    if file.metadata()?.len() != CHANNEL_SIZE as u64 || file.try_lock_shared().is_err() {
        return Ok(None);
    }
    // SAFETY: The owned sidecar is a fixed-length file for its entire lifetime.
    // C++ writes only under the same flock. Renewal uses atomic rename.
    let bytes = unsafe { Mmap::map(&file)? };
    let packet = Packet::decode(&bytes, last);
    Ok(packet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_identity_version_and_length() {
        let mut bytes = vec![0; HEADER + 3];
        bytes[..8].copy_from_slice(b"EGAVIS01");
        for (offset, value) in [(8, 1), (12, HEADER as u32), (16, (HEADER + 3) as u32), (84, 1), (88, 1)] {
            bytes[offset..offset+4].copy_from_slice(&value.to_le_bytes());
        }
        for offset in [24, 32, 40, 48, 56] { bytes[offset] = 1; }
        assert!(Packet::decode(&bytes, None).is_some());
        assert!(Packet::decode(&bytes, Some((1, 1))).is_none());
        assert!(Packet::decode(&bytes[..HEADER], None).is_none());
        bytes[20] = 16;
        assert!(Packet::decode(&bytes, None).is_none());
        bytes[136] = 1;
        assert!(Packet::decode(&bytes, None).is_some());
        bytes[8] = 2;
        assert!(Packet::decode(&bytes, None).is_none());
    }
}
