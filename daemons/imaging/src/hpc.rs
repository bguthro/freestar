//! The hot-pixel map (`start_create_hpc`): the pixels that stand far above their neighbors of the same color in a dark, kept as
//! `<album>/calibration/hpc.bin` (their indices, little-endian u32, on the sensor's own frame) and filled from those neighbors in a
//! stack's frames, and in its dark: a master made cool lacks most of them.

use crate::calib::DIR;
use crate::error::StackError;
use std::path::Path;

/// How far above the middle of its neighbors a pixel must be, in DN of 65535: far over the noise of a 10 s dark, whose level is about
/// 500 and whose noise there is about 12. Measured on a unit at two temperatures (`validation/calib-frames-on-unit.md`): at this step
/// a map made cool holds every pixel that stands 1000 over its neighbors once warm; at 1000 it missed 71 of 179.
const HOT_DN: u16 = 500;
const FILE: &str = "hpc.bin";

/// The middle of the up to four pixels of the same color two away.
fn around(d: &[u16], width: usize, i: usize) -> u16 {
    let (x, y, height) = (i % width, i / width, d.len() / width);
    let mut n = [0u16; 4];
    let mut len = 0;
    for (ok, at) in [(x >= 2, i.wrapping_sub(2)), (x + 2 < width, i + 2), (y >= 2, i.wrapping_sub(2 * width)), (y + 2 < height, i + 2 * width)] {
        if ok {
            n[len] = d[at];
            len += 1;
        }
    }
    let n = &mut n[..len];
    n.sort_unstable();
    // of four, the mean of the middle two
    ((u32::from(n[(len - 1) / 2]) + u32::from(n[len / 2])) / 2) as u16
}

/// The indices of the hot pixels of a dark, in order.
pub fn find(dark: &[u16], width: usize) -> Vec<u32> {
    (0..dark.len()).filter(|&i| dark[i] > around(dark, width, i).saturating_add(HOT_DN)).map(|i| i as u32).collect()
}

/// Fills the mapped pixels of a frame from their neighbors. An index outside the frame is passed over.
pub fn repair(frame: &mut [u16], width: usize, map: &[u32]) {
    for &i in map {
        let i = i as usize;
        if i < frame.len() {
            frame[i] = around(frame, width, i);
        }
    }
}

pub fn write(album: &Path, map: &[u32]) -> Result<(), StackError> {
    let bytes: Vec<u8> = map.iter().flat_map(|i| i.to_le_bytes()).collect();
    let dir = album.join(DIR);
    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(FILE), bytes)).map_err(|_| StackError::WriteFailed)
}

/// The map's indices, on the sensor's frame of `width` by `height`, moved to a saved sub-frame's, which is that turned clockwise
/// (`rotate_cw`). An index outside the sensor is left out.
pub fn turned(map: &[u32], width: usize, height: usize) -> Vec<u32> {
    let turn = |i: usize| (i % width) * height + (height - 1 - i / width);
    map.iter().map(|&i| i as usize).filter(|&i| i < width * height).map(|i| turn(i) as u32).collect()
}

/// A map named by its file: unlike `read`, one that cannot be read is an error.
pub fn read_file(path: &Path) -> Result<Vec<u32>, StackError> {
    std::fs::read(path).map(|b| indices(&b)).map_err(|_| StackError::BadFits)
}

fn indices(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// The stored map; empty when there is none that reads.
pub fn read(album: &Path) -> Vec<u32> {
    read_file(&album.join(DIR).join(FILE)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 32;
    const H: usize = 24;

    /// A dark with the small color-site differences a real one has, and these pixels lit.
    fn dark(hot: &[usize]) -> Vec<u16> {
        let mut d: Vec<u16> = (0..W * H).map(|i| 480 + [0, 6, 9, 3][(i / W % 2) * 2 + i % 2] + (i * 7 % 5) as u16).collect();
        for &i in hot {
            d[i] = 9000;
        }
        d
    }

    #[test]
    fn finds_the_hot_pixels_and_nothing_else_also_at_the_edges() {
        let hot = [0, W - 1, 5 * W + 7, H * W - 1];
        assert_eq!(find(&dark(&hot), W), hot.map(|i| i as u32));
        assert!(find(&dark(&[]), W).is_empty());
    }

    #[test]
    fn a_warm_pixel_is_mapped_while_cool_so_the_map_still_covers_it_warm() {
        // on a unit a pixel 700 DN over its neighbors was over 1000 a few degrees warmer
        let mut d = dark(&[]);
        d[5 * W + 7] += 700;
        d[5 * W + 12] += 300;
        assert_eq!(find(&d, W), [(5 * W + 7) as u32]);
    }

    #[test]
    fn a_hot_pixel_takes_the_middle_of_its_own_colors_neighbors() {
        let hot = [5 * W + 7, 5 * W + 9];
        let mut d = dark(&hot);
        repair(&mut d, W, &[hot[0] as u32, hot[1] as u32]);
        for i in hot {
            let clean = dark(&[])[i];
            assert!(d[i].abs_diff(clean) <= 4, "{i}: {} against {clean}", d[i]);
        }
        repair(&mut d, W, &[u32::MAX]);
    }

    #[test]
    fn the_map_comes_back_as_written_and_a_missing_one_is_empty() {
        let album = std::env::temp_dir().join(format!("freestar-hpc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&album);
        assert!(read(&album).is_empty());
        write(&album, &[3, 70000]).unwrap();
        assert_eq!(read(&album), [3, 70000]);
    }

    #[test]
    fn a_map_given_by_its_file_is_read_and_a_missing_one_is_an_error() {
        let dir = std::env::temp_dir().join(format!("hpc-file-{}", std::process::id()));
        write(&dir, &[3, 70000]).unwrap();
        assert_eq!(read_file(&dir.join(DIR).join(FILE)).unwrap(), [3, 70000]);
        assert!(read_file(&dir.join("none.bin")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_map_of_the_sensor_is_turned_onto_the_saved_frame() {
        // the sensor's frame turned as the stack daemon turns it: the same pixels are the hot ones
        let lit = [0, 5, 3 * 32 + 7, 32 * 24 - 1];
        let raw = freestar_camera::frame::RawFrame { width: W as u32, height: H as u32, data: dark(&lit).into() };
        let saved = freestar_camera::frame::rotate_cw(&raw);
        let mut got = turned(&lit.map(|i| i as u32), W, H);
        got.sort_unstable();
        assert_eq!(got, find(&saved.data, saved.width as usize));
    }
}
