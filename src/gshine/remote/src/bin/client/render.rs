//! Rendu logiciel (softbuffer) de l'image BGRx décodée dans la fenêtre,
//! mise à l'échelle avec conservation du ratio et bandes noires (letterbox).

use super::decoder::Frame;

/// Rectangle où l'image est réellement affichée (coordonnées fenêtre).
#[derive(Clone, Copy, Debug)]
pub struct DestRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub fn fill(buffer: &mut [u32], color: u32) {
    for px in buffer.iter_mut() {
        *px = color;
    }
}

/// Dessine `frame` dans `buffer` (largeur `win_w`) et renvoie le rectangle
/// affiché.
pub fn blit(frame: &Frame, buffer: &mut [u32], win_w: usize, win_h: usize) -> DestRect {
    let fw = frame.width.max(1) as f64;
    let fh = frame.height.max(1) as f64;
    let ww = win_w.max(1) as f64;
    let wh = win_h.max(1) as f64;
    let scale = (ww / fw).min(wh / fh);
    let dw = (fw * scale).floor().max(1.0);
    let dh = (fh * scale).floor().max(1.0);
    let dx = ((ww - dw) / 2.0).floor().max(0.0);
    let dy = ((wh - dh) / 2.0).floor().max(0.0);
    let rect = DestRect {
        x: dx,
        y: dy,
        w: dw,
        h: dh,
    };
    fill(buffer, 0);
    let src = &frame.data;
    let sw = frame.width as usize;
    let sh = frame.height as usize;
    if sw == 0 || sh == 0 || src.len() < sw * sh * 4 {
        return rect;
    }
    let ox = dx as usize;
    let oy = dy as usize;
    let dwi = dw as usize;
    let dhi = dh as usize;
    if sw == dwi && sh == dhi && ox == 0 && oy == 0 && win_w == sw && win_h == sh {
        // Cas courant 1:1 : copie directe sans calcul.
        let n = sw * sh;
        for i in 0..n {
            let o = i * 4;
            let px =
                u32::from_le_bytes([src[o], src[o + 1], src[o + 2], src[o + 3]]) & 0x00ff_ffff;
            buffer[i] = px;
        }
        return rect;
    }
    // Mise à l'échelle bilinéaire, coordonnées source précalculées par colonne.
    let sx_scale = sw as f64 / dwi as f64;
    let sy_scale = sh as f64 / dhi as f64;
    let mut x0s = vec![0usize; dwi];
    let mut x1s = vec![0usize; dwi];
    let mut xfs = vec![0f32; dwi];
    for x in 0..dwi {
        let sx = ((x as f64 + 0.5) * sx_scale - 0.5).clamp(0.0, (sw - 1) as f64);
        let x0 = sx.floor() as usize;
        let x1 = (x0 + 1).min(sw - 1);
        x0s[x] = x0 * 4;
        x1s[x] = x1 * 4;
        xfs[x] = (sx - x0 as f64) as f32;
    }
    for y in 0..dhi {
        let sy = ((y as f64 + 0.5) * sy_scale - 0.5).clamp(0.0, (sh - 1) as f64);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = (sy - y0 as f64) as f32;
        let row0 = y0 * sw * 4;
        let row1 = y1 * sw * 4;
        let out_row = (oy + y) * win_w + ox;
        for x in 0..dwi {
            let fx = xfs[x];
            let p00 = (row0 + x0s[x]) as usize;
            let p01 = (row0 + x1s[x]) as usize;
            let p10 = (row1 + x0s[x]) as usize;
            let p11 = (row1 + x1s[x]) as usize;
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w01 = fx * (1.0 - fy);
            let w10 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            let mut out = 0u32;
            for c in 0..3 {
                let v = src[p00 + c] as f32 * w00
                    + src[p01 + c] as f32 * w01
                    + src[p10 + c] as f32 * w10
                    + src[p11 + c] as f32 * w11;
                out |= ((v + 0.5) as u32).min(255) << (8 * c);
            }
            buffer[out_row + x] = out;
        }
    }
    rect
}

/// Barre de progression de transfert en bas de la fenêtre (bandeau sombre et
/// jauge bleue), dessinée par-dessus l'image distante.
pub fn progress_bar(buffer: &mut [u32], win_w: usize, win_h: usize, fraction: f32) {
    if win_w < 8 || win_h < 8 || buffer.len() < win_w * win_h {
        return;
    }
    let band_h = 34usize.min(win_h);
    let y0 = win_h - band_h;
    let bg = 0x0010_1720u32;
    for y in y0..win_h {
        for x in 0..win_w {
            buffer[y * win_w + x] = bg;
        }
    }
    let margin = 12usize.min(win_w / 4);
    let bar_w = win_w.saturating_sub(margin * 2);
    let bar_h = 10usize;
    let by0 = y0 + (band_h.saturating_sub(bar_h)) / 2;
    let fill_w = ((bar_w as f32) * fraction.clamp(0.0, 1.0)).round() as usize;
    let track = 0x0026_3044u32;
    let accent = 0x005b_8defu32;
    for y in by0..(by0 + bar_h).min(win_h) {
        for x in margin..(margin + bar_w).min(win_w) {
            buffer[y * win_w + x] = if x < margin + fill_w { accent } else { track };
        }
    }
}
