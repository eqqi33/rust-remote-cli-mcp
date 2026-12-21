use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

use crate::infra::platform::capture::CapturedFrame;
use crate::protocol::android::transport::{ClientTransport, FRAME_JPEG, FRAME_TILE};

#[derive(Default)]
pub struct VideoEncoder {
    prev_bgra: Vec<u8>,
    rgb_buf: Vec<u8>,
    jpeg_buf: Vec<u8>,
}

impl VideoEncoder {
    pub fn reset(&mut self) {
        self.prev_bgra.clear();
    }

    /// Encodes `frame` as either a dirty-region delta JPEG tile (`FRAME_TILE`) or full frame (`FRAME_JPEG`).
    /// Returns `Ok(true)` if a frame was sent over the wire, `Ok(false)` if unchanged.
    pub fn encode_and_send(
        &mut self,
        tls: &mut ClientTransport,
        frame: CapturedFrame,
        quality: u8,
    ) -> Result<bool, String> {
        let Some((dx, dy, dw, dh)) =
            compute_dirty_rect(&self.prev_bgra, &frame.bgra, frame.width, frame.height)
        else {
            return Ok(false);
        };

        let total_px = (frame.width as usize) * (frame.height as usize);
        let dirty_px = (dw as usize) * (dh as usize);
        let use_tile = !self.prev_bgra.is_empty() && dirty_px * 100 <= total_px * 45;

        if use_tile {
            self.rgb_buf.resize(dirty_px * 3, 0);
            let fw = frame.width as usize;
            let mut d = 0usize;
            for row in (dy as usize)..((dy + dh) as usize) {
                let row_base = (row * fw + dx as usize) * 4;
                for col in 0..(dw as usize) {
                    let s = row_base + col * 4;
                    self.rgb_buf[d] = frame.bgra[s + 2];
                    self.rgb_buf[d + 1] = frame.bgra[s + 1];
                    self.rgb_buf[d + 2] = frame.bgra[s];
                    d += 3;
                }
            }
            self.jpeg_buf.clear();
            self.jpeg_buf.extend_from_slice(&dx.to_be_bytes());
            self.jpeg_buf.extend_from_slice(&dy.to_be_bytes());
            self.jpeg_buf.extend_from_slice(&dw.to_be_bytes());
            self.jpeg_buf.extend_from_slice(&dh.to_be_bytes());
            let mut encoder = Encoder::new(&mut self.jpeg_buf, quality);
            encoder.set_sampling_factor(SamplingFactor::F_2_2);
            if encoder.encode(&self.rgb_buf, dw, dh, ColorType::Rgb).is_ok() {
                tls.write_frame(FRAME_TILE, &self.jpeg_buf)?;
                self.prev_bgra = frame.bgra;
                return Ok(true);
            }
        } else {
            self.rgb_buf.resize(total_px * 3, 0);
            for i in 0..total_px {
                let s = i * 4;
                let d = i * 3;
                self.rgb_buf[d] = frame.bgra[s + 2];     // R
                self.rgb_buf[d + 1] = frame.bgra[s + 1]; // G
                self.rgb_buf[d + 2] = frame.bgra[s];     // B
            }
            self.jpeg_buf.clear();
            let mut encoder = Encoder::new(&mut self.jpeg_buf, quality);
            encoder.set_sampling_factor(SamplingFactor::F_2_2);
            if encoder
                .encode(&self.rgb_buf, frame.width, frame.height, ColorType::Rgb)
                .is_ok()
            {
                tls.write_frame(FRAME_JPEG, &self.jpeg_buf)?;
                self.prev_bgra = frame.bgra;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Computes the 8px-aligned dirty bounding box `(x, y, w, h)` between two BGRA frames.
/// Returns `None` if identical, or full `(0, 0, width, height)` if `prev` is empty/mismatched.
pub fn compute_dirty_rect(
    prev: &[u8],
    curr: &[u8],
    width: u16,
    height: u16,
) -> Option<(u16, u16, u16, u16)> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || curr.len() < w * h * 4 {
        return None;
    }
    if prev.len() != curr.len() {
        return Some((0, 0, width, height));
    }

    let row_bytes = w * 4;
    let mut min_y = h;
    let mut max_y = 0usize;
    let mut min_x = w;
    let mut max_x = 0usize;

    for y in 0..h {
        let base = y * row_bytes;
        let end = base + row_bytes;
        if prev[base..end] == curr[base..end] {
            continue;
        }
        if y < min_y {
            min_y = y;
        }
        max_y = y;

        // Scan from left to tighten min_x
        let mut lx = 0usize;
        while lx < min_x {
            let o = base + lx * 4;
            if prev[o..o + 4] != curr[o..o + 4] {
                min_x = lx;
                break;
            }
            lx += 1;
        }
        // Scan from right to tighten max_x
        let mut rx = w - 1;
        while rx > max_x {
            let o = base + rx * 4;
            if prev[o..o + 4] != curr[o..o + 4] {
                max_x = rx;
                break;
            }
            rx -= 1;
        }
    }

    if min_y > max_y || min_x > max_x {
        return None;
    }

    // Pad by 8px and align to 8px multiples for clean JPEG 4:2:0 MCU blocks
    let x0 = (min_x.saturating_sub(8) & !7).min(w - 1);
    let y0 = (min_y.saturating_sub(8) & !7).min(h - 1);
    let x1 = ((max_x + 9 + 7) & !7).min(w);
    let y1 = ((max_y + 9 + 7) & !7).min(h);
    Some((
        x0 as u16,
        y0 as u16,
        (x1 - x0).max(1) as u16,
        (y1 - y0).max(1) as u16,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_rect_detects_small_cursor_change_and_identical_frames() {
        let w = 160u16;
        let h = 120u16;
        let base = vec![0u8; (w as usize) * (h as usize) * 4];
        assert_eq!(compute_dirty_rect(&base, &base, w, h), None);

        let mut next = base.clone();
        // Flip a single pixel at (50, 40)
        let idx = (40 * (w as usize) + 50) * 4;
        next[idx] = 255;
        let (dx, dy, dw, dh) = compute_dirty_rect(&base, &next, w, h).unwrap();
        assert!(dx <= 50 && dx + dw > 50);
        assert!(dy <= 40 && dy + dh > 40);
        assert!((dw as usize) * (dh as usize) < (w as usize) * (h as usize) / 4);
    }

    #[test]
    fn dirty_rect_handles_empty_prev_zero_dims_and_corner_clamping() {
        let w = 64u16;
        let h = 48u16;
        let frame = vec![10u8; (w as usize) * (h as usize) * 4];
        assert_eq!(compute_dirty_rect(&[], &frame, w, h), Some((0, 0, w, h)));
        assert_eq!(compute_dirty_rect(&[], &[], 0, 0), None);

        let mut corner = frame.clone();
        let idx = ((h as usize - 1) * (w as usize) + (w as usize - 1)) * 4;
        corner[idx] = 99;
        let (dx, dy, dw, dh) = compute_dirty_rect(&frame, &corner, w, h).unwrap();
        assert_eq!(dx + dw, w);
        assert_eq!(dy + dh, h);
    }
}
