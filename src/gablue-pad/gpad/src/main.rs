// Prototype d'overlay manette pour Gablue — banc de faisabilité.
//
// Ce que le banc démontre :
//   1. une surface zwlr_layer_shell_v1 (layer overlay) s'affiche par-dessus
//      toutes les fenêtres, sans voler le focus clavier (interactivité
//      clavier = none) et en laissant passer la souris (région d'entrée vide) ;
//   2. pendant qu'elle est ouverte, la manette est grabée en evdev
//      (EVIOCGRAB) : Plasma, les jeux et SDL/evdev ne reçoivent plus rien ;
//   3. l'overlay se pilote uniquement avec la manette, qu'il lit lui-même.
//
// Zéro toolkit graphique : wayland-client brut + shm + police bitmap 5x7
// embarquée. Rendu en double buffer (jamais de dessin dans un buffer encore
// affiché : c'était la cause du scintillement).
//
// Usage : gpad [--grab /dev/input/eventN] [--seconds N]

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::sync::{Arc, Mutex};
use std::io::{Read as _, Write as _};
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::time::{Duration, Instant};

use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_output, wl_region, wl_registry, wl_seat,
    wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{
    globals::{registry_queue_init, GlobalList, GlobalListContents},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

mod audio;
mod btscan;
mod capture;
mod clavier;
mod network;

/* ============================ police 5x7 ============================ */

/// Chaque glyphe = 5 colonnes de 7 bits (bit 0 = haut).
fn glyph(c: char) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        'A' => [0x7e, 0x11, 0x11, 0x11, 0x7e],
        'B' => [0x7f, 0x49, 0x49, 0x49, 0x36],
        'C' => [0x3e, 0x41, 0x41, 0x41, 0x22],
        'D' => [0x7f, 0x41, 0x41, 0x22, 0x1c],
        'E' => [0x7f, 0x49, 0x49, 0x49, 0x41],
        'F' => [0x7f, 0x09, 0x09, 0x01, 0x01],
        'G' => [0x3e, 0x41, 0x49, 0x49, 0x7a],
        'H' => [0x7f, 0x08, 0x08, 0x08, 0x7f],
        'I' => [0x00, 0x41, 0x7f, 0x41, 0x00],
        'J' => [0x20, 0x40, 0x41, 0x3f, 0x01],
        'K' => [0x7f, 0x08, 0x14, 0x22, 0x41],
        'L' => [0x7f, 0x40, 0x40, 0x40, 0x40],
        'M' => [0x7f, 0x02, 0x0c, 0x02, 0x7f],
        'N' => [0x7f, 0x04, 0x08, 0x10, 0x7f],
        'O' => [0x3e, 0x41, 0x41, 0x41, 0x3e],
        'P' => [0x7f, 0x09, 0x09, 0x09, 0x06],
        'Q' => [0x3e, 0x41, 0x51, 0x21, 0x5e],
        'R' => [0x7f, 0x09, 0x19, 0x29, 0x46],
        'S' => [0x46, 0x49, 0x49, 0x49, 0x31],
        'T' => [0x01, 0x01, 0x7f, 0x01, 0x01],
        'U' => [0x3f, 0x40, 0x40, 0x40, 0x3f],
        'V' => [0x1f, 0x20, 0x40, 0x20, 0x1f],
        'W' => [0x3f, 0x40, 0x38, 0x40, 0x3f],
        'X' => [0x63, 0x14, 0x08, 0x14, 0x63],
        'Y' => [0x07, 0x08, 0x70, 0x08, 0x07],
        'Z' => [0x61, 0x51, 0x49, 0x45, 0x43],
        '0' => [0x3e, 0x51, 0x49, 0x45, 0x3e],
        '1' => [0x00, 0x42, 0x7f, 0x40, 0x00],
        '2' => [0x42, 0x61, 0x51, 0x49, 0x46],
        '3' => [0x21, 0x41, 0x45, 0x4b, 0x31],
        '4' => [0x18, 0x14, 0x12, 0x7f, 0x10],
        '5' => [0x27, 0x45, 0x45, 0x45, 0x39],
        '6' => [0x3c, 0x4a, 0x49, 0x49, 0x30],
        '7' => [0x01, 0x71, 0x09, 0x05, 0x03],
        '8' => [0x36, 0x49, 0x49, 0x49, 0x36],
        '9' => [0x06, 0x49, 0x49, 0x29, 0x1e],
        '-' => [0x08, 0x08, 0x08, 0x08, 0x08],
        '.' => [0x00, 0x60, 0x60, 0x00, 0x00],
        ':' => [0x00, 0x36, 0x36, 0x00, 0x00],
        '/' => [0x20, 0x10, 0x08, 0x04, 0x02],
        '>' => [0x41, 0x22, 0x14, 0x08, 0x00],
        '(' => [0x00, 0x1c, 0x22, 0x41, 0x00],
        ')' => [0x00, 0x41, 0x22, 0x1c, 0x00],
        '*' => [0x14, 0x08, 0x3e, 0x08, 0x14],
        '+' => [0x08, 0x08, 0x3e, 0x08, 0x08],
        '%' => [0x62, 0x64, 0x08, 0x13, 0x23],
        '?' => [0x02, 0x01, 0x59, 0x09, 0x06],
        '<' => [0x00, 0x08, 0x14, 0x22, 0x41],
        _ => [0x00, 0x00, 0x00, 0x00, 0x00], // espace
    }
}

struct Canvas<'a> {
    px: &'a mut [u32],
    w: usize,
    h: usize,
    /// police vectorielle du style MODERNE ; `None` = bitmap 5×7 (RETRO)
    police: Option<&'a fontdue::Font>,
    /// décalage horizontal de TOUT le dessin : sert à faire glisser le
    /// contenu pendant un changement de page (l'en-tête reste immobile)
    ox: i32,
    /// zone de dessin (x0, y0, x1, y1) : le contenu qui glisse ne débordera
    /// ni sur l'en-tête, ni sur le pied, ni hors du panneau
    clip: Option<(i32, i32, i32, i32)>,
}

impl<'a> Canvas<'a> {
    /// Le pixel est-il dans la zone de découpe ? (les bornes du buffer sont
    /// déjà vérifiées par les boucles appelantes)
    fn ok(&self, x: i32, y: i32) -> bool {
        match self.clip {
            Some((x0, y0, x1, y1)) => x >= x0 && y >= y0 && x < x1 && y < y1,
            None => true,
        }
    }

    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x = x + self.ox;
        for yy in y.max(0)..(y + h).min(self.h as i32) {
            for xx in x.max(0)..(x + w).min(self.w as i32) {
                if self.clip.is_some() && !self.ok(xx, yy) {
                    continue;
                }
                self.px[yy as usize * self.w + xx as usize] = color;
            }
        }
    }

    /// Remplissage vertical en dégradé (deux couleurs ARGB de même alpha).
    fn rect_v(&mut self, x: i32, y: i32, w: i32, h: i32, haut: u32, bas: u32) {
        if h <= 0 {
            return;
        }
        for yy in 0..h {
            let t = if h > 1 { yy as f32 / (h - 1) as f32 } else { 0.0 };
            let mel = |a: u32, b: u32| -> u32 {
                (a as f32 + (b as f32 - a as f32) * t).round() as u32
            };
            let c = argb(
                mel((haut >> 24) & 0xff, (bas >> 24) & 0xff),
                mel((haut >> 16) & 0xff, (bas >> 16) & 0xff),
                mel((haut >> 8) & 0xff, (bas >> 8) & 0xff),
                mel(haut & 0xff, bas & 0xff),
            );
            self.rect(x, y + yy, w, 1, c);
        }
    }

    /// Rectangle à coins arrondis qui **n'efface rien** : les pixels hors du
    /// quart de cercle restent tels quels. À utiliser pour tout ce qui se pose
    /// SUR le panneau (sillon et poignée du curseur, interrupteur, cadre de la
    /// boîte de choix). Le cadre **extérieur** du panneau, lui, utilise
    /// `coins_fond()`, qui évide les coins vers la couleur du dessous.
    fn rrect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x = x + self.ox;
        let r = r.min(w / 2).min(h / 2);
        for yy in y.max(0)..(y + h).min(self.h as i32) {
            // distance au bord arrondi le plus proche (0 dans la bande pleine)
            let dy = if yy < y + r {
                y + r - yy
            } else if yy > y + h - 1 - r {
                yy - (y + h - 1 - r)
            } else {
                0
            };
            let recul = if dy > 0 {
                r - (((r * r - dy * dy) as f64).sqrt()) as i32
            } else {
                0
            };
            for xx in (x + recul).max(0)..(x + w - recul).min(self.w as i32) {
                if self.clip.is_some() && !self.ok(xx, yy) {
                    continue;
                }
                self.px[yy as usize * self.w + xx as usize] = color;
            }
        }
    }

    /// Idem en dégradé vertical. C'est ce qu'il faut pour une **sélection** :
    /// `rect_v` + `coins()` évide les coins (transparent), donc sous un voile on
    /// voit la fenêtre derrière — une pastille « ronde » qui redevient un
    /// rectangle dès qu'une fenêtre blanche passe derrière le menu système.
    fn rrect_v(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, haut: u32, bas: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x = x + self.ox;
        let r = r.min(w / 2).min(h / 2);
        let interp = |t: f32, a: u32, b: u32| -> u32 {
            let f = |c: u32| (c & 0xff) as f32;
            let (aa, ab) = ((a >> 24) & 0xff, (b >> 24) & 0xff);
            let can = (aa as f32 + (ab as f32 - aa as f32) * t) as u32;
            let cr = (f(a >> 16) + (f(b >> 16) - f(a >> 16)) * t) as u32;
            let cg = (f(a >> 8) + (f(b >> 8) - f(a >> 8)) * t) as u32;
            let cb = (f(a) + (f(b) - f(a)) * t) as u32;
            argb(can.min(255), cr.min(255), cg.min(255), cb.min(255))
        };
        for yy in y.max(0)..(y + h).min(self.h as i32) {
            let dy = if yy < y + r {
                y + r - yy
            } else if yy > y + h - 1 - r {
                yy - (y + h - 1 - r)
            } else {
                0
            };
            let recul = if dy > 0 {
                r - (((r * r - dy * dy) as f64).sqrt()) as i32
            } else {
                0
            };
            let t = (yy - y) as f32 / (h - 1).max(1) as f32;
            let c = interp(t, haut, bas);
            for xx in (x + recul).max(0)..(x + w - recul).min(self.w as i32) {
                if self.clip.is_some() && !self.ok(xx, yy) {
                    continue;
                }
                self.px[yy as usize * self.w + xx as usize] = c;
            }
        }
    }

    /// Comme `coins()`, mais les pixels hors du quart de cercle prennent
    /// `fond` au lieu de devenir transparents. Indispensable dès qu'un cadre
    /// arrondi est posé **sur un voile** : effacer à zéro y percerait un trou
    /// jusqu'au bureau (quatre encoches claires aux coins, constaté à l'usage).
    fn coins_fond(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, fond: u32) {
        if r <= 0 {
            return;
        }
        let mut poser = |cx: i32, cy: i32| {
            if cx >= 0 && cy >= 0 && cx < self.w as i32 && cy < self.h as i32 && self.ok(cx, cy) {
                self.px[cy as usize * self.w + cx as usize] = fond;
            }
        };
        for dy in 0..r {
            for dx in 0..r {
                let (ddx, ddy) = (r - dx, r - dy);
                if ddx * ddx + ddy * ddy > r * r {
                    poser(x + dx, y + dy);
                    poser(x + w - 1 - dx, y + dy);
                    poser(x + dx, y + h - 1 - dy);
                    poser(x + w - 1 - dx, y + h - 1 - dy);
                }
            }
        }
    }

    /// Filet horizontal qui s'efface vers la droite (séparateurs, en-tête).
    /// Même filet, mais il s'efface vers la **gauche** (symétrique du titre
    /// centré).
    fn filet_fondu_inv(&mut self, x: i32, y: i32, w: i32, a_max: u32, c: u32) {
        if w <= 0 {
            return;
        }
        let (r, g, b) = (
            ((c >> 16) & 0xff) as f32,
            ((c >> 8) & 0xff) as f32,
            (c & 0xff) as f32,
        );
        // 2 px d'épaisseur : à 1 px le filet disparaissait sur le papier peint
        // (constaté « pas assez visible »)
        for dy in 0..2 {
            for i in 0..w {
                let a = a_max * (i as u32 + 1) / w as u32;
                self.melanger_a(x + i, y + dy, r, g, b, a as f32 / 255.0);
            }
        }
    }

    /// Filet horizontal qui s'efface vers la droite. Il **se mélange** au pixel
    /// existant (`melanger_a`) au lieu de l'écraser : écrire un pixel translucide
    /// remplace le pixel du panneau, donc le trait trouait l'opacité et laissait
    /// passer le fond d'écran (rendu « ligne totalement transparente » en
    /// RÉGLAGES, teintée par le papier peint).
    fn filet_fondu(&mut self, x: i32, y: i32, w: i32, a_max: u32, c: u32) {
        if w <= 0 {
            return;
        }
        let (r, g, b) = (
            ((c >> 16) & 0xff) as f32,
            ((c >> 8) & 0xff) as f32,
            (c & 0xff) as f32,
        );
        for dy in 0..2 {
            for i in 0..w {
                let a = a_max - (a_max * i as u32) / w as u32;
                self.melanger_a(x + i, y + dy, r, g, b, a as f32 / 255.0);
            }
        }
    }

    /// Blit d'une icône RGBA réduite à `taille` (moyenne de boîte, alpha
    /// mélangé au fond). Pas de lissage bilinéaire : le panneau assume le
    /// rendu net.
    fn icone(&mut self, x: i32, y: i32, taille: i32, ic: &Icone) {
        self.image(x, y, taille, taille, ic);
    }

    /// Idem, à une taille libre : le logo d'un jeu garde son ratio (le caller
    /// calcule `tw`/`th`), une icône carrée passe par [`Canvas::icone`].
    fn image(&mut self, x: i32, y: i32, tw: i32, th: i32, ic: &Icone) {
        if ic.w <= 0 || ic.h <= 0 || tw <= 0 || th <= 0 {
            return;
        }
        for dy in 0..th {
            let sy0 = dy * ic.h / th;
            let sy1 = ((dy + 1) * ic.h / th).max(sy0 + 1).min(ic.h);
            for dx in 0..tw {
                let sx0 = dx * ic.w / tw;
                let sx1 = ((dx + 1) * ic.w / tw).max(sx0 + 1).min(ic.w);
                let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
                for sy in sy0..sy1 {
                    for sx in sx0..sx1 {
                        let i = ((sy * ic.w + sx) * 4) as usize;
                        let al = ic.px[i + 3] as u32;
                        r += ic.px[i] as u32 * al;
                        g += ic.px[i + 1] as u32 * al;
                        b += ic.px[i + 2] as u32 * al;
                        a += al;
                        n += 1;
                    }
                }
                if a == 0 || n == 0 {
                    continue;
                }
                self.melanger(
                    x + dx,
                    y + dy,
                    (a / n) as u8,
                    (r / a) as u8,
                    (g / a) as u8,
                    (b / a) as u8,
                );
            }
        }
    }

    /// Mélange alpha « source over » sur le pixel existant.
    fn melanger(&mut self, x: i32, y: i32, sa: u8, sr: u8, sg: u8, sb: u8) {
        let x = x + self.ox;
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || !self.ok(x, y) {
            return;
        }
        let i = y as usize * self.w + x as usize;
        let dst = self.px[i];
        let da = (dst >> 24) as u32;
        let sa = sa as u32;
        let out = sa + da * (255 - sa) / 255;
        let mix = |s: u8, d: u32| -> u32 {
            if out == 0 {
                return 0;
            }
            ((s as u32 * sa) + (d * da * (255 - sa) / 255)) / out
        };
        self.px[i] = argb(
            out & 0xff,
            mix(sr, (dst >> 16) & 0xff) & 0xff,
            mix(sg, (dst >> 8) & 0xff) & 0xff,
            mix(sb, dst & 0xff) & 0xff,
        );
    }

    /// Largeur réelle d'un texte, dans la police active (les deux styles n'ont
    /// pas la même : la bitmap est à chasse fixe, la TTF proportionnelle).
    fn largeur(&self, s: &str, scale: i32) -> i32 {
        match self.police {
            Some(f) => {
                let px = 9.0 * scale as f32;
                joli(s)
                    .chars()
                    .map(|c| f.metrics(c, px).advance_width)
                    .sum::<f32>()
                    .ceil() as i32
            }
            None => s.chars().count() as i32 * 6 * scale,
        }
    }

    /// Largeur d'un texte **sans** la casse de phrase de `joli` : pour les
    /// textes dynamiques (noms d'appareils, sorties HDMI…) dont la casse
    /// d'origine doit être conservée en MODERNE.
    fn largeur_brut(&self, s: &str, scale: i32) -> i32 {
        match self.police {
            Some(f) => {
                let px = 9.0 * scale as f32;
                s.chars()
                    .map(|c| f.metrics(c, px).advance_width)
                    .sum::<f32>()
                    .ceil() as i32
            }
            None => s.chars().count() as i32 * 6 * scale,
        }
    }

    /// Texte tronqué (« … » remplacé par un point) pour tenir dans `max_w`.
    fn text_fit(&mut self, x: i32, y: i32, s: &str, scale: i32, color: u32, max_w: i32) {
        if self.largeur(s, scale) <= max_w {
            self.text(x, y, s, scale, color);
            return;
        }
        let point = self.largeur(".", scale);
        let mut out = String::new();
        let mut w = 0;
        for ch in s.chars() {
            let mut tmp = [0u8; 4];
            let cw = self.largeur(ch.encode_utf8(&mut tmp), scale);
            if w + cw + point > max_w {
                break;
            }
            out.push(ch);
            w += cw;
        }
        out.push('.');
        self.text(x, y, &out, scale, color);
    }

    /// Texte qui **rétrécit** au lieu d'être tronqué : on descend l'échelle
    /// (3 → 2) tant que ça ne tient pas dans `max_w`, puis `text_fit` tronque
    /// en dernier recours. La légende de la fenêtre active (souvent un titre
    /// de jeu) dépassait 21 caractères à l'échelle 3 et finissait en « … » ;
    /// le nom du paquet publié par glauncher est encore plus long.
    fn text_reduit(
        &mut self,
        x: i32,
        y: i32,
        s: &str,
        scale_max: i32,
        scale_min: i32,
        color: u32,
        max_w: i32,
    ) {
        let mut scale = scale_max.max(scale_min);
        while scale > scale_min && self.largeur(s, scale) > max_w {
            scale -= 1;
        }
        self.text_fit(x, y, s, scale, color, max_w);
    }

    /// Comme [`Canvas::text_fit`], mais **sans** `joli` : la casse et les
    /// accents de `texte_dynamique` sont rendus tels quels (un modèle
    /// « VX2718-2KPC » ou un SSID en capitales ne sont pas abaissés).
    fn text_fit_brut(&mut self, x: i32, y: i32, s: &str, scale: i32, color: u32, max_w: i32) {
        if self.largeur_brut(s, scale) <= max_w {
            self.text_brut(x, y, s, scale, color);
            return;
        }
        let ttf = self.police.is_some();
        let (point, suffixe) = if ttf {
            (self.largeur_brut("…", scale), "…")
        } else {
            (3 * 6 * scale, "...")
        };
        let mut out = String::new();
        let mut w = 0;
        for ch in s.chars() {
            let mut tmp = [0u8; 4];
            let cw = self.largeur_brut(ch.encode_utf8(&mut tmp), scale);
            if w + cw + point > max_w {
                break;
            }
            out.push(ch);
            w += cw;
        }
        // MODERNE : couper de préférence sur le dernier mot entier, pour ne
        // pas laisser une syllabe orpheline (« … (PS5) Inte… »)
        if ttf {
            if let Some(pos) = out.rfind(' ') {
                if pos * 2 > out.len() && pos > 0 {
                    out.truncate(pos);
                }
            }
        }
        out.push_str(suffixe);
        self.text_brut(x, y, &out, scale, color);
    }

    fn text_reduit_brut(
        &mut self,
        x: i32,
        y: i32,
        s: &str,
        scale_max: i32,
        scale_min: i32,
        color: u32,
        max_w: i32,
    ) {
        let mut scale = scale_max.max(scale_min);
        while scale > scale_min && self.largeur_brut(s, scale) > max_w {
            scale -= 1;
        }
        self.text_fit_brut(x, y, s, scale, color, max_w);
    }

    /// Texte : bitmap 5×7 (RETRO) ou police vectorielle (MODERNE).
    fn text(&mut self, x: i32, y: i32, s: &str, scale: i32, color: u32) {
        if let Some(f) = self.police {
            // MODERNE : casse de phrase (le RETRO reste en capitales bitmap)
            self.text_ttf(f, x, y, &joli(s), scale, color);
            return;
        }
        let mut cx = x;
        for ch in s.chars() {
            let g = glyph(ch);
            for (col, bits) in g.iter().enumerate() {
                for row in 0..7 {
                    if bits & (1 << row) != 0 {
                        self.rect(
                            cx + col as i32 * scale,
                            y + row as i32 * scale,
                            scale,
                            scale,
                            color,
                        );
                    }
                }
            }
            cx += 6 * scale;
        }
    }

    /// Texte tel quel, sans la casse de phrase de [`joli`] : le clavier
    /// virtuel affiche des symboles et des libellés composés (« L2+L1/R1 »)
    /// que la casse de phrase abîmerait.
    fn text_brut(&mut self, x: i32, y: i32, s: &str, scale: i32, color: u32) {
        if let Some(f) = self.police {
            self.text_ttf(f, x, y, s, scale, color);
            return;
        }
        let mut cx = x;
        for ch in s.chars() {
            let g = glyph(ch);
            for (col, bits) in g.iter().enumerate() {
                for row in 0..7 {
                    if bits & (1 << row) != 0 {
                        self.rect(
                            cx + col as i32 * scale,
                            y + row as i32 * scale,
                            scale,
                            scale,
                            color,
                        );
                    }
                }
            }
            cx += 6 * scale;
        }
    }

    /// Texte vectoriel, anticrénelé. `9 px × scale` par cran : la hauteur de
    /// capitale tombe autour de `7 × scale`, comme la bitmap, donc toutes les
    /// mises en page existantes tiennent sans retouche.
    fn text_ttf(&mut self, f: &fontdue::Font, x: i32, y: i32, s: &str, scale: i32, color: u32) {
        let px = 9.0 * scale as f32;
        // La bitmap 5×7 dessine ses capitales de `y` à `y + 7*scale`. La TTF,
        // calée sur son ASCENDANCE, posait son texte ~5 px plus bas : dans la
        // pastille de sélection il collait au bord inférieur. On cale donc la
        // ligne de base sur la hauteur d'une capitale, pour que les deux
        // polices occupent exactement la même boîte (mêmes marges partout).
        let cap = f.metrics('H', px).height as f32;
        let base = y as f32 + cap;
        let a = ((color >> 24) & 0xff) as f32 / 255.0;
        let cr = ((color >> 16) & 0xff) as f32;
        let cg = ((color >> 8) & 0xff) as f32;
        let cb = (color & 0xff) as f32;
        let mut cx = x as f32;
        for ch in s.chars() {
            let (m, bmp) = f.rasterize(ch, px);
            if m.width > 0 && m.height > 0 {
                let ox = cx.round() as i32 + m.xmin;
                let oy = base.round() as i32 - m.ymin - m.height as i32;
                for gy in 0..m.height {
                    for gx in 0..m.width {
                        let cov = bmp[gy * m.width + gx] as f32 / 255.0 * a;
                        if cov > 0.02 {
                            self.melanger_a(ox + gx as i32, oy + gy as i32, cr, cg, cb, cov);
                        }
                    }
                }
            }
            cx += m.advance_width;
        }
    }

    /// « over » prémultiplié d'un pixel (anticrénelage du texte vectoriel et
    /// des glyphes). Le buffer est en `Argb8888` prémultiplié.
    fn melanger_a(&mut self, x: i32, y: i32, r: f32, g: f32, b: f32, a: f32) {
        let x = x + self.ox;
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || !self.ok(x, y) {
            return;
        }
        let i = y as usize * self.w + x as usize;
        let d = self.px[i];
        let da = ((d >> 24) & 0xff) as f32 / 255.0;
        let dr = ((d >> 16) & 0xff) as f32;
        let dg = ((d >> 8) & 0xff) as f32;
        let db = (d & 0xff) as f32;
        let oa = a + da * (1.0 - a);
        let or = r * a + dr * (1.0 - a);
        let og = g * a + dg * (1.0 - a);
        let ob = b * a + db * (1.0 - a);
        let q = |v: f32| v.clamp(0.0, 255.0) as u32;
        self.px[i] = argb(q(oa * 255.0), q(or), q(og), q(ob));
    }

    /// Multiplie l'opacité de **tout** le tampon (fondu du menu système). Le
    /// format est prémultiplié, donc les quatre canaux prennent le même
    /// facteur : la composante alpha reste cohérente avec les couleurs.
    fn appliquer_opacite(&mut self, f: f32) {
        if f >= 0.999 {
            return;
        }
        let k = (f.clamp(0.0, 1.0) * 256.0) as u32;
        for p in self.px.iter_mut() {
            let v = *p;
            if v == 0 {
                continue;
            }
            let a = ((((v >> 24) & 0xff) * k) >> 8) << 24;
            let r = ((((v >> 16) & 0xff) * k) >> 8) << 16;
            let g = ((((v >> 8) & 0xff) * k) >> 8) << 8;
            let b = ((v & 0xff) * k) >> 8;
            *p = a | r | g | b;
        }
    }

}

/* ============================ couleurs ARGB ============================ */

const fn argb(a: u32, r: u32, g: u32, b: u32) -> u32 {
    (a << 24) | (r << 16) | (g << 8) | b
}

/// ARGB **prémultiplié** : c'est le format du buffer (`Argb8888`) — un pixel
/// translucide écrit en couleur pleine ressort sinon plus clair que voulu.
const fn argb_p(a: u32, r: u32, g: u32, b: u32) -> u32 {
    argb(a, r * a / 255, g * a / 255, b * a / 255)
}

/* ============================== styles ============================== */

/// Palette **et** géométrie du panneau : un style EST un `Theme`. Le dessin ne
/// cite aucune constante de couleur, sinon changer de style obligerait à
/// repasser sur chaque `rect()`.
#[derive(Clone, Copy)]
struct Theme {
    accent: u32,
    txt: u32,
    dim: u32,
    ok: u32,
    warn: u32,
    /// liseré intérieur du panneau
    edge: u32,
    /// fond du panneau, dégradé vertical (haut → bas)
    fond_haut: u32,
    fond_bas: u32,
    /// surbrillance de la ligne sélectionnée (dégradé)
    sel_haut: u32,
    sel_bas: u32,
    /// voile derrière le menu système
    shade: u32,
    /// curseur de réglage : creux, remplissage, graduations, poignée
    piste: u32,
    piste_plein: u32,
    /// rail de l'interrupteur éteint : assez clair pour se voir sur le panneau
    /// sombre (avec `piste`, on ne distinguait que le bouton)
    rail: u32,
    poignee: u32,
    poignee_bord: u32,
    /// curseur **sur la ligne sélectionnée** : la surbrillance y est claire,
    /// une poignée blanche sur pastille blanche disparaîtrait — ces variantes
    /// garantissent le contraste.
    curseur_piste_sur: u32,
    curseur_plein_sur: u32,
    curseur_poignee_sur: u32,
    curseur_bord_sur: u32,
    /// couleurs de texte **sur** la surbrillance : le style Deck éclaircit la
    /// ligne sélectionnée, ses gris doivent donc s'assombrir pour rester lisibles
    sel_txt: u32,
    sel_dim: u32,
    sel_ok: u32,
    sel_warn: u32,
    /// rayons des coins du panneau et de la surbrillance (0 = angles droits)
    rayon: i32,
    rayon_sel: i32,
    /// barre d'accent à gauche de la ligne sélectionnée (0 = aucune)
    barre: i32,
    /// barre d'accent en haut du panneau (0 = aucune)
    barre_haut: i32,
    /// ombre portée (0 = pas d'ombre)
    ombre: u32,
    /// cartes des pages dédiées (audio) : fond, bord, tuile d'icône et
    /// pastilles d'état/action
    carte_haut: u32,
    carte_bas: u32,
    carte_bord: u32,
    carte_icone: u32,
    carte_icone_actif: u32,
    pastille_action_txt: u32,
}

impl Theme {
    /// Couleur de texte à employer sur la ligne sélectionnée : identité quand
    /// la surbrillance est sombre, version sombre quand elle est claire (Deck).
    fn sur(&self, c: u32, sel: bool) -> u32 {
        if !sel {
            return c;
        }
        if c == self.txt {
            self.sel_txt
        } else if c == self.dim {
            self.sel_dim
        } else if c == self.ok {
            self.sel_ok
        } else if c == self.warn {
            self.sel_warn
        } else {
            c
        }
    }
}

/// **RETRO** (seul style, ex-DECK) : fond presque noir, accent bleu Steam,
/// **surbrillance claire en pastille**, police bitmap 5×7. C'est la signature
/// « console » ; MODERNE en reprend exactement couleurs et géométrie.
fn theme_retro() -> Theme {
    Theme {
        accent: argb(0xff, 0x1a, 0x9f, 0xff),
        txt: argb(0xff, 0xf2, 0xf6, 0xfa),
        dim: argb(0xff, 0x9a, 0xa9, 0xb8),
        ok: argb(0xff, 0x59, 0xd9, 0x8e),
        warn: argb(0xff, 0xff, 0x7b, 0x6b),
        edge: argb(0xff, 0x26, 0x30, 0x3b),
        fond_haut: argb(0xe8, 0x1b, 0x23, 0x2c),
        fond_bas: argb(0xe8, 0x0c, 0x11, 0x17),
        sel_haut: argb_p(0xf2, 0xf4, 0xf7, 0xfa),
        sel_bas: argb_p(0xe6, 0xd5, 0xdd, 0xe6),
        shade: argb_p(0xdc, 0x04, 0x06, 0x0a),
        // sillon visible sur le panneau sombre : avec 0x1e2832 il se confondait
        // avec le fond et l'on ne voyait que la poignée (constaté en RETRO)
        piste: argb(0xff, 0x2c, 0x38, 0x46),
        piste_plein: argb(0xff, 0x1a, 0x9f, 0xff),
        rail: argb(0xff, 0x3a, 0x47, 0x56),
        poignee: argb(0xff, 0xf2, 0xf6, 0xfa),
        poignee_bord: argb(0xff, 0x0a, 0x0e, 0x13),
        // pastille blanche : poignée bleue à contour sombre (une poignée
        // blanche sur blanc ne se voyait pas)
        curseur_piste_sur: argb(0xff, 0x2c, 0x38, 0x46),
        curseur_plein_sur: argb(0xff, 0x1a, 0x9f, 0xff),
        curseur_poignee_sur: argb(0xff, 0x1a, 0x9f, 0xff),
        curseur_bord_sur: argb(0xff, 0x0c, 0x11, 0x17),
        sel_txt: argb(0xff, 0x0c, 0x11, 0x17),
        sel_dim: argb(0xff, 0x3a, 0x46, 0x52),
        sel_ok: argb(0xff, 0x11, 0x69, 0x3c),
        sel_warn: argb(0xff, 0xa6, 0x25, 0x1c),
        rayon: 16,
        rayon_sel: 20,
        barre: 0,
        barre_haut: 0,
        ombre: argb_p(0x88, 0, 0, 0),
        carte_haut: argb(0xff, 0x1c, 0x26, 0x31),
        carte_bas: argb(0xff, 0x15, 0x1d, 0x26),
        carte_bord: argb(0xff, 0x2b, 0x38, 0x47),
        carte_icone: argb(0xff, 0x24, 0x30, 0x3e),
        carte_icone_actif: argb(0xff, 0x1b, 0x3c, 0x2e),
        pastille_action_txt: argb(0xff, 0x06, 0x12, 0x1e),
    }
}

/// Genre d'appareil d'une ligne audio (choisit le pictogramme de la tuile).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GenreAudio {
    Sortie,
    Hdmi,
    Entree,
    Appli,
    Manette,
}

/// Sortie/entrée audio appartenant à une manette Sony (DualShock 4 ou
/// DualSense, USB ou Bluetooth) : on cherche dans le nom pactl, la
/// description et le device — jamais le libellé/le moniteur, où un téléviseur
/// « Sony » ferait une fausse manette.
fn audio_est_manette(noms: &[&str]) -> bool {
    const MOTS: [&str; 5] = ["dualsense", "dualshock", "ds4", "playstation", "dualsense-neo"];
    noms.iter().any(|nom| {
        let n = nom.to_lowercase();
        MOTS.iter().any(|mot| n.contains(mot))
    })
}

/// Arc de cercle point par point (tracé de 2 px) : ondes du haut-parleur,
/// anse du micro. `a0`/`a1` en radians, 0 = droite, π/2 = bas.
fn dessiner_arc(cv: &mut Canvas, cx: i32, cy: i32, r: i32, a0: f32, a1: f32, ep: i32, color: u32) {
    let pas = 0.08f32;
    let mut a = a0;
    while a <= a1 {
        let px = cx + (a.cos() * r as f32).round() as i32;
        let py = cy + (a.sin() * r as f32).round() as i32;
        cv.rrect(px - ep / 2, py - ep / 2, ep, ep, ep / 2, color);
        a += pas;
    }
}

/// Haut-parleur + ondes, dans une boîte de 24 px.
fn dessiner_haut_parleur(cv: &mut Canvas, gx: i32, gy: i32, c: u32) {
    cv.rrect(gx + 1, gy + 8, 6, 8, 1, c);
    cv.rect(gx + 6, gy + 7, 3, 10, c);
    cv.rect(gx + 9, gy + 5, 3, 14, c);
    cv.rect(gx + 12, gy + 2, 3, 20, c);
    dessiner_arc(cv, gx + 14, gy + 12, 5, -0.8, 0.8, 2, c);
    dessiner_arc(cv, gx + 14, gy + 12, 9, -0.7, 0.7, 2, c);
}

/// Écran (sortie HDMI/DP), dans une boîte de 24 px ; l'écran est évidé dans
/// la couleur de la tuile.
fn dessiner_ecran(cv: &mut Canvas, gx: i32, gy: i32, c: u32, fond: u32) {
    cv.rrect(gx + 1, gy + 3, 22, 15, 3, c);
    cv.rect(gx + 3, gy + 5, 18, 11, fond);
    cv.rect(gx + 10, gy + 18, 4, 3, c);
    cv.rrect(gx + 6, gy + 21, 12, 2, 1, c);
}

/// Micro sur pied, dans une boîte de 24 px.
fn dessiner_micro(cv: &mut Canvas, gx: i32, gy: i32, c: u32) {
    cv.rrect(gx + 8, gy + 1, 8, 14, 4, c);
    dessiner_arc(cv, gx + 12, gy + 10, 7, 0.0, std::f32::consts::PI, 2, c);
    cv.rect(gx + 11, gy + 17, 2, 4, c);
    cv.rrect(gx + 7, gy + 21, 10, 2, 1, c);
}

/// Double croche (flux d'une application), dans une boîte de 24 px.
fn dessiner_note(cv: &mut Canvas, gx: i32, gy: i32, c: u32) {
    cv.rrect(gx + 1, gy + 15, 9, 7, 3, c);
    cv.rrect(gx + 13, gy + 15, 9, 7, 3, c);
    cv.rect(gx + 8, gy + 2, 2, 15, c);
    cv.rect(gx + 20, gy + 2, 2, 15, c);
    cv.rrect(gx + 8, gy + 2, 14, 3, 1, c);
}

/// Manette (sortie/micro d'une DualShock 4 ou DualSense), dans une boîte de
/// 24 px : corps arrondi, deux poignées, croix et boutons évidés dans la
/// couleur de la tuile.
fn dessiner_manette(cv: &mut Canvas, gx: i32, gy: i32, c: u32, fond: u32) {
    cv.rrect(gx + 1, gy + 6, 22, 11, 5, c);
    cv.rrect(gx + 1, gy + 11, 8, 9, 4, c);
    cv.rrect(gx + 15, gy + 11, 8, 9, 4, c);
    // croix directionnelle (gauche)
    cv.rect(gx + 5, gy + 10, 6, 2, fond);
    cv.rect(gx + 7, gy + 8, 2, 6, fond);
    // boutons (droite) : losange de 4 points
    cv.rrect(gx + 17, gy + 8, 2, 2, 1, fond);
    cv.rrect(gx + 15, gy + 10, 2, 2, 1, fond);
    cv.rrect(gx + 19, gy + 10, 2, 2, 1, fond);
    cv.rrect(gx + 17, gy + 12, 2, 2, 1, fond);
}

/// Clés de style (ce qu'on écrit dans le fichier de config) et libellés (ce
/// qu'affiche la ligne `STYLE`). L'ordre est celui du curseur.
const STYLE_KEYS: [&str; 2] = ["retro", "moderne"];
const STYLE_OPTS: [&str; 2] = ["RETRO", "MODERNE"];

/// MODERNE n'est pas un autre thème : c'est le MÊME (couleurs et géométrie)
/// avec une police vectorielle et des glyphes de manette dessinés. Un seul
/// langage visuel, deux habillages.
fn theme_pour(_idx: usize) -> Theme {
    theme_retro()
}

/// « moderne »/« modern » → 1 ; tout le reste (retro, deck, steam, nu,
/// breeze — anciens noms) → 0. Jamais d'échec au démarrage.
fn style_normalise(nom: &str) -> usize {
    match nom.trim().to_ascii_lowercase().as_str() {
        "moderne" | "modern" | "ttf" => 1,
        _ => 0,
    }
}

/// Police de MODERNE, embarquée dans le binaire (Noto Sans, **licence Apache
/// 2.0** — `assets/LICENSE-NotoSans.txt`). Chargée une fois au démarrage, pas
/// à chaque dessin.
const POLICE_TTF: &[u8] = include_bytes!("../assets/NotoSans-Regular.ttf");

fn charger_police() -> Option<fontdue::Font> {
    match fontdue::Font::from_bytes(POLICE_TTF, fontdue::FontSettings::default()) {
        Ok(f) => {
            println!("POLICE Noto Sans (TTF) chargee");
            Some(f)
        }
        Err(e) => {
            eprintln!("police: chargement impossible ({e}) — retour police bitmap");
            None
        }
    }
}

/// Fichier où le style choisi dans `REGLAGES` est mémorisé.
fn chemin_style() -> Option<String> {
    std::env::var("HOME")
        .ok()
        .map(|h| format!("{h}/.config/gablue/gpad-style"))
}

fn lire_style() -> Option<String> {
    std::fs::read_to_string(chemin_style()?).ok()
}

fn ecrire_style(cle: &str) {
    let Some(c) = chemin_style() else { return };
    if let Some(d) = std::path::Path::new(&c).parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Err(e) = std::fs::write(&c, format!("{cle}\n")) {
        eprintln!("style: ecriture {c}: {e}");
    }
    println!("STYLE SAUVE {cle}");
}

/* ============================ manette ============================ */

const FPS_OPTS: [(&str, i32); 7] = [
    ("30", 30),
    ("48", 48),
    ("60", 60),
    ("90", 90),
    ("120", 120),
    ("165", 165),
    ("SANS LIMITE", 0),
];
/// Durées de buffer de replay proposées (secondes), 30 s par défaut.
const REPR_OPTS: [(&str, u32); 5] = [
    ("15", 15),
    ("30", 30),
    ("60", 60),
    ("120", 120),
    ("300", 300),
];
// ordre croissant de gauche à droite : désactivé en premier
const MH_OPTS: [(&str, &str); 3] = [
    ("MASQUE", "masque"),
    ("PAR DEFAUT", "defaut"),
    ("HORIZONTAL", "horizontal"),
];

/// Une ligne du menu. Les réglages vivent **dans la liste** : pas de
/// sous-menu, pas de panneau secondaire — on se pose sur la ligne, et
/// gauche/droite change la valeur, appliquée aussitôt.
///
/// Exception, les **catégories** : l'accueil est un menu de sous-menus
/// (`SousMenu`), et chaque catégorie est une page à part. C'est un niveau de
/// navigation, pas un second panneau : même liste, même rendu, même retour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entree {
    Action(&'static str),
    /// application/media : ouvre si fermé, ferme si ouvert
    Appli(&'static str),
    /// sortie par défaut (« volume général »)
    Volume,
    /// volume du flux du jeu en cours (PID du lanceur et descendants)
    VolumeJeu,
    /// volume du flux d'une application compagne (vidéo lancée à côté)
    VolumeApp,
    /// sélecteur jeu ⇄ application compagne (n'existe que si une app est
    /// ouverte à côté d'un jeu)
    Basculer,
    /// ferme l'application compagne ouverte derrière le jeu (libellé dynamique
    /// FERMER YOUTUBE / FERMER GABLUE TV / FERMER JELLYFIN)
    FermerAppli,
    Mango,
    Fps,
    /// durée du buffer de replay (secondes)
    Duree,
    /// en-tête = fenêtre active : A ouvre la liste des fenêtres
    Fenetre,
    /// une fenêtre de la liste (index dans `fenetres`)
    Autre(usize),
    /// entrée de l'accueil : ouvre la catégorie (libellé, catégorie)
    SousMenu(&'static str, Cat),
    /// style visuel (NU / DECK / BREEZE), appliqué à chaud
    Style,
    /// optimiser au premier plan : booster cgroup de Plasma (CPU ×100 et VRAM
    /// réservée à la fenêtre active), basculé par A
    Booster,
    // --- capture (réglages de `gpad-rec`, fichier recorder.conf) ---
    Codec,
    Qualite,
    /// format et qualité des captures d'écran (lus par `gpad-shot`)
    ShotFormat,
    ShotQualite,
    Reso,
    FpsRec,
    Curseur,
    /// démarre le replay seul quand un jeu LGP/WGP est lancé (désactivé par défaut)
    AutoReplay,
    /// séparateur de section, non sélectionnable : la page CAPTURE mélangeait
    /// les réglages vidéo et ceux des captures d'écran (demandé le 25/11/2026)
    Titre(&'static str),
    /// ligne dynamique du scan Bluetooth manuel (état courant)
    ScanEtat,
    /// ligne dynamique du scan Bluetooth manuel (nombre de manettes trouvées)
    ScanTrouves,
    // --- page MANETTES : appairage Bluetooth manuel (choix explicite) ---
    /// lance / arrête la recherche à la demande (libellé suit l'état)
    ScanManettes,
    /// état « recherche en cours » de la page MANETTES (non sélectionnable)
    ManettesRecherche,
    /// message d'étape, de succès ou d'erreur BlueZ (non sélectionnable)
    ManettesMessage,
    /// manette de l'inventaire Bluetooth (index dans `manettes_appareils`)
    Manette(usize),
    /// aucune manette connue (non sélectionnable)
    ManettesVide,
    /// page MANETTE : nom, état et batterie de la manette choisie
    ManetteTitre,
    /// page MANETTE : action principale (Synchroniser / Connecter / Déconnecter)
    ManettePrimaire,
    /// page MANETTE : oublier l'appairage (suppression de l'entrée BlueZ)
    ManetteOublier,
    // --- page RESEAU : filaire et Wi-Fi via NetworkManager (nmcli) ---
    /// relance un scan Wi-Fi à la demande (libellé suit l'état)
    ScanReseau,
    /// message d'étape, de succès ou d'erreur réseau (non sélectionnable)
    ReseauMessage,
    /// interface filaire (index dans `reseau_instantane.filaires`)
    Filaire(usize),
    /// réseau Wi-Fi (index dans `reseau_instantane.reseaux`)
    Wifi(usize),
    /// aucune interface ou aucun réseau (non sélectionnable)
    ReseauVide,
    // --- page AUDIO : sorties, entrées et routage par application (pactl) ---
    /// sortie audio (index dans `audio_instantane.sorties`)
    AudioSortie(usize),
    /// entrée audio (index dans `audio_instantane.entrees`)
    AudioEntree(usize),
    /// application qui émet du son (index dans `audio_groupes`)
    AudioAppli(usize),
    /// message d'étape, de succès ou d'erreur audio (non sélectionnable)
    AudioMessage,
    /// application dont on choisit la sortie (titre, non sélectionnable)
    AudioAppliTitre,
    /// en-tête de section sur les pages audio (barre d'accent + filet)
    AudioSection(&'static str),
    /// section vide de la page audio (non sélectionnable)
    AudioVide(&'static str),
}

/// Nom de session posé par `wayland-sessions/gablue-gaming.desktop`
/// (`DesktopNames`) : la session console = KWin nu, sans plasmashell. Même
/// règle et même nom que `glauncher::mode` — ne pas en inventer une seconde.
const SESSION_CONSOLE: &str = "GablueGaming";

/// Session console déduite de l'environnement (cœur testable).
fn est_session_console(session: Option<&str>, current: Option<&str>) -> bool {
    let nommee = |v: &str| v.split([':', ';']).any(|n| n.trim() == SESSION_CONSOLE);
    session.is_some_and(nommee) || current.is_some_and(nommee)
}

/// Robinet de banc d'essai : `GPAD_MODE=console|desktop` (comme
/// `GLAUNCHER_MODE` du launcher).
fn session_console() -> bool {
    match std::env::var("GPAD_MODE").ok().as_deref() {
        Some("console") => return true,
        Some("desktop") => return false,
        _ => {}
    }
    est_session_console(
        std::env::var("XDG_SESSION_DESKTOP").ok().as_deref(),
        std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
    )
}

/// L'accueil : **les gestes du quotidien à plat**, puis les réglages en
/// catégories. Un domaine d'une ou deux lignes n'a pas de page (aller dans un
/// sous-menu pour un geste coûte un appui) : ses lignes sont ici. Une
/// catégorie ne reste que si elle porte au moins trois lignes propres
/// (demandé le 24/11/2026).
///
/// Ordre = fréquence d'usage en jeu : la fenêtre, ses volumes, la bascule
/// jeu ⇄ app, puis pointer / saisir, la capture, et seulement ensuite les
/// réglages (qu'on change une fois).
///
/// `FERMER` et `PLEIN ECRAN` n'y sont **plus** (demandé le 25/11/2026) : ce
/// sont des actions de la fenêtre, elles vivent dans la page de l'en-tête
/// (A sur le nom de la fenêtre) — et sans fenêtre active l'accueil n'a donc
/// aucune ligne qui ne pourrait pas s'appliquer.
/// Libellé de la ligne de scan Bluetooth manuel de la page MANETTES : elle
/// dit ce que l'appui fait à cet instant (lancer / arrêter).
fn libelle_scan_manettes(en_cours: bool) -> &'static str {
    if en_cours {
        "ARRETER LA RECHERCHE"
    } else {
        "RECHERCHER UNE MANETTE"
    }
}

/// Libellé de la ligne de scan Wi-Fi de la page RESEAU.
fn libelle_scan_reseau(en_cours: bool) -> &'static str {
    if en_cours {
        "SCAN EN COURS..."
    } else {
        "SCANNER LES RESEAUX"
    }
}

/// Texte dynamique (réseau, manettes, audio) : tel quel en MODERNE
/// (accents/casse naturels), capitales ASCII en RETRO (la bitmap n'a ni
/// minuscules ni accents).
fn texte_dynamique(police_ttf: bool, s: &str) -> String {
    if police_ttf {
        s.to_string()
    } else {
        maj_ascii(s)
    }
}

/// Ordre d'affichage de l'inventaire : connectées, appairées, puis les autres ;
/// à état égal, ordre alphabétique du nom (stable d'un rafraîchissement à l'autre).
fn trier_appareils(appareils: &mut [gablue_pads::Appareil]) {
    appareils.sort_by_key(|a| {
        (
            !a.connecte,
            !a.apparie,
            a.nom.to_lowercase(),
            a.mac.clone(),
        )
    });
}

/// Batterie affichable : seulement si la manette est **connectée**. BlueZ
/// garde la dernière valeur en cache après déconnexion (pas une mesure live) ;
/// l'afficher sur une manette débranchée mentait (relevé le 30/12/2026).
fn batterie_visible(appareil: &gablue_pads::Appareil) -> Option<u8> {
    appareil.connecte.then_some(appareil.batterie).flatten()
}

/// État lisible d'une manette Bluetooth (sans accents pour la bitmap RETRO ;
/// la casse de phrase MODERNE rétablit les accents via `ACCENTS`).
fn etat_appareil(appareil: &gablue_pads::Appareil) -> &'static str {
    if appareil.connecte {
        "CONNECTEE"
    } else if appareil.apparie {
        "APPAIREE"
    } else {
        "NON APPAIREE"
    }
}

/// Résumé d'inventaire pour le journal (et le banc) : MAC, nom, état,
/// appairage, connexion et batterie, séparés par `; `.
fn resume_appareils(appareils: &[gablue_pads::Appareil]) -> String {
    appareils
        .iter()
        .map(|a| {
            format!(
                "{}|{}|{}|apparie={}|connecte={}|batterie={:?}",
                a.mac,
                a.nom,
                etat_appareil(a),
                a.apparie,
                a.connecte,
                a.batterie
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Texte dynamique ramené en capitales ASCII : la bitmap RETRO n'a ni
/// minuscules ni accents, et MODERNE applique `joli()` (même langage que les
/// libellés maison) plutôt qu'un mélange de casse et d'accents crus.
fn maj_ascii(s: &str) -> String {
    s.replace('à', "A")
        .replace('â', "A")
        .replace('ä', "A")
        .replace('é', "E")
        .replace('è', "E")
        .replace('ê', "E")
        .replace('ë', "E")
        .replace('î', "I")
        .replace('ï', "I")
        .replace('ô', "O")
        .replace('ö', "O")
        .replace('ù', "U")
        .replace('û', "U")
        .replace('ü', "U")
        .replace('ç', "C")
        .replace('œ', "OE")
        .replace('…', "...")
        .replace('À', "A")
        .replace('Â', "A")
        .replace('Ä', "A")
        .replace('É', "E")
        .replace('È', "E")
        .replace('Ê', "E")
        .replace('Ë', "E")
        .replace('Î', "I")
        .replace('Ï', "I")
        .replace('Ô', "O")
        .replace('Ö', "O")
        .replace('Ù', "U")
        .replace('Û', "U")
        .replace('Ü', "U")
        .replace('Ç', "C")
        .replace('Œ', "OE")
        .to_uppercase()
}

fn accueil_items(dispo: Dispo) -> Vec<Entree> {
    // CONSOLE : pas d'en-tête cliquable (il ouvrait une page sans objet en
    // jeu) — la fermeture prend la première ligne, `BASCULER` le suit, AU-DESSUS
    // des volumes (demandé le 25/11/2026). Elle **dit ce qu'elle ferme** :
    // « FERMER LE JEU » quand la fenêtre active est un jeu publié,
    // « FERMER L'APPLICATION » sinon (demandé le 29/11/2026). BUREAU :
    // l'en-tête reste un bouton (page de la fenêtre active) et les volumes
    // gardent leur place sous lui ; aucune ligne `BASCULER`, quel que soit
    // l'état des fenêtres.
    let mut items = if dispo.console {
        let mut v = Vec::new();
        let jeu_en_cours = dispo.fenetre_jeu || dispo.jeu_publie;
        if dispo.app_active.is_some() {
            // l'application compagne est devant (même pendant une partie) :
            // la fermer ne touche pas au jeu ; le libellé est dynamique
            v.push(Entree::Action("FERMER L'APPLICATION"));
        } else if dispo.jeu_publie {
            // partie en cours sans fenêtre de jeu (fenêtre déjà détruite
            // pendant une sortie lente, lanceur lancé sans lui) : aucune
            // fenêtre à fermer, on force la FIN du jeu
            v.push(Entree::Action(FORCER_FERMETURE));
        } else if !dispo.fenetre_lanceur {
            // jamais de fermeture quand la fenêtre active est un lanceur de
            // jeux : ce n'est pas une cible de partie, et `FERMER
            // L'APPLICATION` y annonçait qu'on allait fermer la bibliothèque
            // (vécu 01/12/2026)
            v.push(Entree::Action(libelle_fermer(dispo.fenetre_jeu)));
        }
        if jeu_en_cours {
            // « fermer le jeu » puis relancer la même partie, sans quitter la
            // session ; le geste existe dans cette session jeu seulement
            v.push(Entree::Action("RELANCER LE JEU"));
            // une appli compagne ouverte derrière le jeu : on peut la fermer
            // sans quitter la partie (le jeu reste devant)
            if dispo.app_compagne.is_some() && dispo.app_active.is_none() {
                v.push(Entree::FermerAppli);
            }
        }
        if dispo.bascule {
            v.push(Entree::Basculer);
        }
        v
    } else {
        vec![Entree::Fenetre]
    };
    // les volumes d'abord, juste sous le nom de la fenêtre : c'est le seul
    // réglage qu'on touche en jouant (demandé le 25/11/2026)
    items.push(Entree::Volume);
    if dispo.jeu {
        items.push(Entree::VolumeJeu);
    }
    if dispo.app {
        items.push(Entree::VolumeApp);
    }
    // `BASCULER` n'existe QU'EN MODE JEU (console), sous `FERMER` : au bureau,
    // il n'a pas de sens (KWin fait Alt-Tab) et il encombrait l'accueil dès
    // qu'une app compagne tournait — retiré le 27/11/2026, déjà demandé.
    // Le geste reste accessible hors panneau par Home+L2/R2.
    items.push(Entree::Action("CAPTURE ECRAN"));
    items.push(Entree::Action("ENREGISTRER UNE VIDEO"));
    // `SAUVER` AVANT l'interrupteur (demandé le 27/11/2026) : buffer en marche,
    // c'est la sauvegarde qu'on vient chercher, et « ACTIVER LE REPLAY » y
    // arrête en réalité le buffer — le laisser en tête faisait cliquer la
    // ligne qui ment sur ce qu'elle fait.
    if dispo.replay {
        items.push(Entree::Action("SAUVER REPLAY"));
    }
    // Libellé qui suit l'état : buffer en marche, la ligne l'ARRÊTE — « ACTIVER »
    // y mentait sur ce qu'elle fait (corrigé le 27/11/2026).
    items.push(Entree::Action(if dispo.replay {
        "ARRETER LE REPLAY"
    } else {
        "ACTIVER LE REPLAY"
    }));
    // Souris et clavier APRÈS la capture et le replay (demandé le 27/11/2026) :
    // ce sont les gestes de jeu, ils passent avant les outils ponctuels.
    items.push(Entree::Action("MODE SOURIS"));
    items.push(Entree::Action("CLAVIER VIRTUEL"));
    // appairage Bluetooth manuel : page dédiée, choix explicite des manettes
    items.push(Entree::Action("MANETTES BLUETOOTH"));
    items.extend([
        Entree::SousMenu("OPTIONS D'AFFICHAGE", Cat::Affichage),
        Entree::SousMenu("OPTIONS DE CAPTURE", Cat::Capture),
        // audio (sorties, entrées, routage par application) et réseau :
        // pages dédiées comme les manettes Bluetooth, en dernier sur
        // l'accueil (demandé le 30/12/2026)
        Entree::Action("OPTIONS AUDIO"),
        Entree::Action("OPTIONS RESEAU"),
    ]);
    items
}

/// Entrées du menu qui **lancent des jeux** : la bibliothèque, le frontend
/// d'émulation et Steam (Big Picture). Elles ne s'ouvrent pas par-dessus une
/// partie en cours.
fn lanceur_de_jeu(nom: &str) -> bool {
    matches!(nom, "GLAUNCHER" | "EMULATIONSTATION" | "STEAM")
}

/// Frontend que l'ouverture de `nom` fait fermer (« un seul frontend vivant »).
///
/// Steam et ES-DE se remplacent l'un l'autre : deux frontends à la fois se
/// disputent la manette et l'input grab. `fermer-applis` fait le travail en
/// épargnant la cible. La bibliothèque n'est pas un frontend : elle **épargne
/// Steam** (voir `fermer_autres_applis`), sinon y revenir tuerait Big Picture
/// et le jeu en cours — et `BASCULER SUR GLAUNCHER` n'aurait plus de retour.
fn frontend_remplace(nom: &str) -> Option<&'static str> {
    match nom {
        "STEAM" => Some("EMULATIONSTATION"),
        "EMULATIONSTATION" => Some("STEAM"),
        _ => None,
    }
}

/// Correspondance classe/desktop d'une appli du menu (minuscules, testés en
/// sous-chaîne) — sauf **Steam**, comparé à l'identique : un jeu Steam porte
/// une classe `steam_app_<appid>` ou `steam_proton`, et `contains("steam")`
/// prendrait le jeu pour le client (activation au lieu de lancement, bascule
/// et « lanceurs masqués » faux). Vécu au banc le 07/12/2026.
fn appli_correspond(nom: &str, class: &str, desktop: &str) -> bool {
    let class = class.to_lowercase();
    let desktop = desktop.to_lowercase();
    if nom == "STEAM" {
        return class == "steam" || desktop == "com.valvesoftware.steam";
    }
    motifs_appli(nom)
        .iter()
        .any(|m| class.contains(m) || desktop.contains(m))
}

/// La fenêtre active est-elle un **lanceur de jeux** (glauncher, ES-DE,
/// Steam) ? Sur la classe et le nom `.desktop` seulement : un titre de jeu peut
/// contenir n'importe quoi. La correspondance est celle de la page APPLIS
/// (`appli_correspond`), donc Steam y est comparé à l'identique.
fn fenetre_lanceur(class: &str, desktop: &str) -> bool {
    ["GLAUNCHER", "EMULATIONSTATION", "STEAM"]
        .iter()
        .any(|nom| appli_correspond(nom, class, desktop))
}

/// Insère ou retire les **lanceurs de jeux** de la liste des applis selon
/// qu'un jeu tourne. Renvoie `true` si la liste a changé.
///
/// `GLAUNCHER` cachait déjà l'écran noir d'une bibliothèque par-dessus le jeu ;
/// ES-DE est un lanceur au même titre (signalé le 29/11/2026 : il pouvait
/// démarrer pendant une partie), et Steam (Big Picture) aussi — un jeu Steam
/// déclaré (`gablue-steam-run`) écrit le même `running.txt`. Pure et testée :
/// une condition inversée réinsérait les lignes à chaque passe (`APPLIS avec
/// GLAUNCHER` en boucle, vu au banc le 29/11/2026).
fn applis_selon_jeu(applis: &mut Vec<Entree>, jeu: bool) -> bool {
    let mut change = false;
    // places d'origine, juste après l'en-tête de fenêtre
    for (i, nom) in ["GLAUNCHER", "EMULATIONSTATION", "STEAM"]
        .into_iter()
        .enumerate()
    {
        let e = Entree::Appli(nom);
        let present = applis.contains(&e);
        if jeu && present {
            applis.retain(|x| *x != e);
            change = true;
        } else if !jeu && !present {
            applis.insert((i + 1).min(applis.len()), e);
            change = true;
        }
    }
    change
}

/// Ligne de fermeture quand un jeu tourne **sans fenêtre** : la fermeture de
/// fenêtre n'a plus de cible (PID 0, « FERMER: PID INCONNU »), et attendre la
/// fin du processus peut prendre longtemps — Goat Sim 3 met 10-15 s à mourir
/// après la destruction de sa fenêtre (retries du SDK Epic, `EOS`), d'où la
/// demande du 06/12/2026. L'action vise **ce jeu seul** (`forcer_fermeture`) :
/// jamais `killthemall`, qui emporterait les autres jeux et émulateurs —
/// `TOUT FERMER` reste le geste large du menu système.
const FORCER_FERMETURE: &str = "FORCER LA FERMETURE DU JEU";
/// Clé d'armement de la fermeture de l'application compagne derrière le jeu
/// (`Entree::FermerAppli`), distincte des actions statiques.
const CLE_FERMER_APPLI: &str = "FERMER APPLI";

/// Libellé de la ligne de fermeture de l'accueil console : elle **dit ce
/// qu'elle ferme** (demandé le 29/11/2026) — un jeu publié ou une application.
fn libelle_fermer(fenetre_jeu: bool) -> &'static str {
    if fenetre_jeu {
        "FERMER LE JEU"
    } else {
        "FERMER L'APPLICATION"
    }
}

/// Libellé de `BASCULER` : il nomme la **cible**, pas le geste.
fn libelle_bascule(sur_app: bool) -> &'static str {
    if sur_app {
        "BASCULER SUR LE JEU"
    } else {
        "BASCULER SUR L'APPLICATION"
    }
}

/// Libellé de la ligne `BASCULER` du panneau : elle nomme la **cible réelle**.
/// Avec un jeu publié, c'est le jeu ou l'app selon le focus. Sans jeu, la cible
/// est **glauncher** quand l'app a le focus (retour à la bibliothèque, signalé
/// le 06/12/2026) ; sinon l'application compagne. Promettre un jeu absent
/// serait faux (ligne proposée sans jeu depuis le 01/12/2026).
fn libelle_bascule_pour(sur_app: bool, jeu: bool, launcher: bool) -> &'static str {
    if jeu {
        libelle_bascule(sur_app)
    } else if cible_bascule_sans_jeu(sur_app, launcher) {
        "BASCULER SUR GLAUNCHER"
    } else {
        "BASCULER SUR L'APPLICATION"
    }
}

/// Cible de `BASCULER` quand aucun jeu ne tourne : `true` = glauncher,
/// `false` = l'application compagne. L'app devant et la bibliothèque ouverte →
/// retour à la bibliothèque ; sinon l'app (retour depuis la bibliothèque, ou
/// aucune autre cible). Même décision pour le libellé et pour l'activation :
/// une seule fonction, testée.
fn cible_bascule_sans_jeu(sur_app: bool, launcher: bool) -> bool {
    sur_app && launcher
}

/// Menu système (Home maintenu, `--console`) : la veille d'abord — c'est la
/// seule action réversible — puis le mode de **l'autre** session, « tout
/// fermer », et les sorties. Deux chemins voulus avec la page `SYSTEME`
/// (décidé le 24/11/2026).
///
/// Le sens du mode suit la session courante : depuis le bureau on passe en
/// console (`MODE JEU`), depuis la console on revient au bureau. Il était écrit
/// `MODE BUREAU` en dur, donc le menu annonçait « MODE BUREAU » alors qu'on y
/// était déjà, et ne proposait jamais la console (constaté le 25/11/2026).
fn menu_systeme(
    console: bool,
    manette_bt: bool,
    scan_actif: bool,
    scan_succes: bool,
) -> Vec<Entree> {
    // Pendant le scan manuel, le menu reste bloqué sur l'état du scan : seule
    // l'action « ARRETER LE SCAN » (ou la connexion d'une manette) en sort.
    if scan_actif {
        return vec![
            Entree::ScanEtat,
            Entree::ScanTrouves,
            Entree::Action("ARRETER LE SCAN"),
        ];
    }
    if scan_succes {
        return vec![Entree::ScanEtat, Entree::ScanTrouves];
    }
    let mut v = vec![
        Entree::Action("MISE EN VEILLE"),
        Entree::Action(if console { "MODE BUREAU" } else { "MODE JEU" }),
        Entree::Action("TOUT FERMER"),
    ];
    if manette_bt {
        v.push(Entree::Action("DECONNECTER LA MANETTE"));
    }
    v.push(Entree::Action("FERMER LA SESSION"));
    v.push(Entree::Action("REDEMARRER"));
    v.push(Entree::Action("ETEINDRE"));
    v
}

/// Sortie du menu autorisée ? Pendant un scan manuel, seule la fin du scan
/// (ouvert par ARRETER LE SCAN / connexion) ou un signal de session (`quitter`)
/// permet de fermer le menu.
fn sortie_menu_autorisee(scan_actif: bool, quitter: bool) -> bool {
    !scan_actif || quitter
}

/// Quelle liste reconstruire quand un état change : celle de l'accueil du
/// panneau, ou celle du **menu système** en `--console`. Un seul point de
/// décision, testé : `accueil_items` posée en console remplaçait les sorties
/// par les options du panneau dès que le buffer de replay tournait (vécu le
/// 26/11/2026 en session jeu — invisible au bureau, où rien n'appelle la
/// reconstruction dans ce mode).
fn liste_accueil(
    console: bool,
    session_console: bool,
    manette_bt: bool,
    scan_actif: bool,
    scan_succes: bool,
    dispo: Dispo,
) -> Vec<Entree> {
    if console {
        menu_systeme(session_console, manette_bt, scan_actif, scan_succes)
    } else {
        accueil_items(dispo)
    }
}

/// Curseur d'ouverture propre à la session console : l'accueil y commence par
/// `FERMER`, donc on vise le premier volume (demandé le 25/11/2026) pour qu'un
/// appui réflexe en ouvrant ne ferme pas le jeu. Au bureau, `None` : c'est la
/// fenêtre active qui décide, dans la boucle (`index_entete`).
fn curseur_console(session_console: bool, liste: &[Entree]) -> Option<usize> {
    if !session_console {
        return None;
    }
    liste.iter().position(|e| *e == Entree::Volume)
}

/// Page `FENETRE` (A sur l'en-tête) : les actions de la fenêtre active. Elles
/// ne sont **pas** sur l'accueil (demandé le 25/11/2026) — `FERMER` et
/// `PLEIN ECRAN` sans fenêtre n'auraient aucune cible, et l'en-tête ouvre
/// directement la liste quand il n'y a rien à fermer.
fn fenetre_items(console: bool, relancer_wgp_lgp: bool) -> Vec<Entree> {
    let mut v = vec![Entree::Action("FERMER")];
    // au bureau, une application `.wgp`/`.lgp` (gwine/lgplaunch) au premier
    // plan peut être tuée puis relancée comme en mode jeu, juste sous FERMER
    if relancer_wgp_lgp {
        v.push(Entree::Action("RELANCER LE JEU"));
    }
    // en console, la page n'est plus atteignable (l'en-tête n'est pas un
    // bouton) et la liste des fenêtres n'apporte rien : un jeu est devant
    if !console {
        v.push(Entree::Action("PLEIN ECRAN"));
        v.push(Entree::Action("CHOISIR FENETRE"));
    }
    v
}

/// Catégories de l'accueil : **une page seulement pour les domaines qui en
/// valent une** (au moins trois lignes propres). `JEU`, `FENETRES`, `SON`,
/// `PERF` et `MANETTE` ont disparu le 24/11/2026 : leurs lignes sont des
/// gestes de l'accueil, et `PERF` a été absorbé par `AFFICHAGE` (VRR, HUD et
/// limite de FPS sont le même sujet). `SYSTEME` a disparu le 25/11/2026 : ses
/// lignes vivent dans le menu système (Home maintenu), deux chemins pour les
/// mêmes sorties n'apportaient rien (demandé par l'utilisateur).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cat {
    Affichage,
    Capture,
}

/// Quel flux audio une ligne de volume pilote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cible {
    Jeu,
    App,
}

/// Ce qui existe au moment où une liste est construite (accueil et
/// catégories) : une ligne dont l'objet n'existe pas (pas de replay, pas de
/// flux audio, pas d'app compagne) n'est pas proposée du tout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Dispo {
    replay: bool,
    jeu: bool,
    app: bool,
    /// une application compagne est ouverte à côté du jeu : le sélecteur
    bascule: bool,
    /// la fenêtre active **est un jeu** (publication du lanceur) : la ligne
    /// `FERMER` de l'accueil console dit alors ce qu'elle ferme
    fenetre_jeu: bool,
    /// un jeu est publié mais sa fenêtre n'est pas active : la fermeture ne
    /// peut viser aucune fenêtre, l'accueil console propose de forcer la fin
    /// du jeu (sortie lente : la fenêtre est déjà détruite, le processus vit)
    jeu_publie: bool,
    /// la fenêtre active est un **lanceur de jeux** (glauncher, ES-DE) : notre
    /// propre bibliothèque, pas une cible — l'accueil console ne propose pas
    /// de la fermer (constaté le 01/12/2026)
    fenetre_lanceur: bool,
    /// nom court de l'application compagne **active** (YOUTUBE, GABLUE TV,
    /// JELLYFIN) : la ligne de fermeture dit alors FERMER YOUTUBE, etc.
    app_active: Option<&'static str>,
    /// nom court de l'application compagne **ouverte**, même derrière le jeu :
    /// une ligne dédiée permet de la fermer sans quitter la partie
    app_compagne: Option<&'static str>,
    /// session console (`GablueGaming`, KWin nu) : le menu propose de revenir
    /// au bureau au lieu d'y passer, et la page FENETRE n'offre pas la bascule
    /// de plein écran (tout y est plein écran)
    console: bool,
}

impl Cat {
    fn nom(self) -> &'static str {
        match self {
            Cat::Affichage => "OPTIONS D'AFFICHAGE",
            Cat::Capture => "OPTIONS DE CAPTURE",
        }
    }

    /// Les lignes de la catégorie, dans l'ordre d'affichage. L'en-tête de
    /// fenêtre est en tête de la page : il garde sa hauteur nulle et sa ligne
    /// propre, mais le curseur doit pouvoir s'y poser (A y ouvre les actions de
    /// la fenêtre active).
    ///
    /// `Dispo` décide des lignes conditionnelles (même règle qu'avant : une
    /// ligne annonçant « INACTIF » n'apprend rien).
    fn entrees(self, _dispo: Dispo) -> Vec<Entree> {
        match self {
            // `PERF` a été absorbé : HUD, limite de FPS, VRR et priorité
            // CPU/VRAM sont le même sujet (ce qu'on voit, et à quelle vitesse)
            Cat::Affichage => vec![
                Entree::Fenetre,
                Entree::Fps,
                Entree::Mango,
                Entree::Action("VRR"),
                Entree::Booster,
                Entree::Style,
            ],
            // plus que des réglages : les actions (enregistrer, capture,
            // replay) sont sur l'accueil, à un appui d'ouverture
            // deux sections : ce que `gpad-rec` enregistre (vidéo, replay)
            // d'abord — c'est l'usage courant en jeu — puis les captures
            // d'écran, qui n'ont rien à voir (demandé le 25/11/2026)
            Cat::Capture => vec![
                Entree::Fenetre,
                Entree::Titre("VIDEO"),
                Entree::Qualite,
                Entree::Codec,
                Entree::Reso,
                Entree::FpsRec,
                Entree::Curseur,
                Entree::Duree,
                Entree::AutoReplay,
                Entree::Titre("IMAGE"),
                Entree::ShotFormat,
                Entree::ShotQualite,
            ],
        }
    }
}

/// Pages du panneau : accueil (menu des catégories), une catégorie, la liste
/// des applications et les deux pages de fenêtres (aller-retour).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Accueil,
    Categorie(Cat),
    Applis,
    /// actions de la fenêtre active (ancienne « boîte de choix ») : une PAGE,
    /// comme la liste des fenêtres — même présentation, même retour
    Fenetre,
    Fenetres,
    /// appairage Bluetooth manuel : scan à la demande et inventaire des manettes
    Manettes,
    /// actions d'une manette choisie (Synchroniser/Connecter/Déconnecter,
    /// Oublier avec confirmation)
    Manette,
    /// réseau filaire et Wi-Fi : scan à la demande, choix et connexion
    Reseau,
    /// audio : sorties, entrées et applications qui émettent du son
    Audio,
    /// choix de la sortie d'une application (aller-retour depuis Audio)
    AudioAppli,
}

/// Pages de premier niveau, dans l'ordre de L1/R1. Les sous-pages (une
/// catégorie, la liste des fenêtres) n'en font pas partie : elles
/// appartiennent à la page qui les a ouvertes.
const ORDRE_PAGES: [Page; 2] = [Page::Accueil, Page::Applis];

impl Page {
    /// Page à hauteurs variables (catégories de 56 px, lignes de réglage de
    /// 86) : son défilement se compte en lignes, pas en fenêtres fixes.
    /// L'accueil en fait partie : 8 catégories débordent d'un écran 720p, et
    /// sans défilement les deux dernières seraient inatteignables.
    fn defilante(self) -> bool {
        matches!(
            self,
            Page::Accueil
                | Page::Categorie(_)
                | Page::Manettes
                | Page::Manette
                | Page::Reseau
                | Page::Audio
                | Page::AudioAppli
        )
    }
}

impl Entree {
    fn nom(self) -> &'static str {
        match self {
            Entree::Action(n) | Entree::Appli(n) => n,
            Entree::FermerAppli => "FERMER L'APPLICATION",
            Entree::Volume => "VOLUME GENERAL",
            Entree::VolumeJeu => "VOLUME JEU",
            Entree::VolumeApp => "VOLUME APP",
            // le libellé dit toujours où l'on va, jamais d'où l'on vient
            Entree::Basculer => "BASCULER",
            Entree::Mango => "MANGOHUD",
            Entree::Fps => "FPS MAX",
            Entree::Duree => "DUREE REPLAY",
            Entree::Fenetre => "FENETRE ACTIVE",
            Entree::Autre(_) => "FENETRE",
            Entree::SousMenu(t, _) => t,
            Entree::Style => "STYLE",
            // « priorité à la fenêtre active » : le libellé exact demandé
            // (« optimiser au premier plan », 24 caractères) déborderait à
            // l'échelle 3 (18 caractères tiennent), d'où ce libellé court —
            // la section PERFORMANCE dit le domaine.
            Entree::Booster => "PRIORITE ACTIVE",
            Entree::Codec => "CODEC",
            Entree::Qualite => "QUALITE",
            Entree::ShotFormat => "FORMAT PHOTO",
            Entree::ShotQualite => "QUALITE PHOTO",
            Entree::Reso => "RESOLUTION",
            Entree::FpsRec => "FPS",
            Entree::Curseur => "CURSEUR",
            Entree::AutoReplay => "REPLAY AUTOMATIQUE",
            Entree::Titre(t) => t,
            Entree::ScanEtat => "ETAT DU SCAN",
            Entree::ScanTrouves => "APPAREILS TROUVES",
            Entree::ScanManettes => "RECHERCHER UNE MANETTE",
            Entree::ManettesRecherche => "RECHERCHE EN COURS",
            Entree::ManettesMessage => "MESSAGE",
            Entree::Manette(_) => "MANETTE",
            Entree::ManettesVide => "AUCUNE MANETTE",
            Entree::ManetteTitre => "MANETTE",
            Entree::ManettePrimaire => "ACTION",
            Entree::ManetteOublier => "OUBLIER L'APPAIRAGE",
            Entree::ScanReseau => "SCANNER LES RESEAUX",
            Entree::ReseauMessage => "MESSAGE",
            Entree::Filaire(_) => "FILAIRE",
            Entree::Wifi(_) => "WIFI",
            Entree::ReseauVide => "AUCUN RESEAU",
            Entree::AudioSortie(_) => "SORTIE AUDIO",
            Entree::AudioEntree(_) => "ENTREE AUDIO",
            Entree::AudioAppli(_) => "APPLICATION",
            Entree::AudioMessage => "MESSAGE",
            Entree::AudioAppliTitre => "SORTIE APPLICATION",
            Entree::AudioSection(t) => t,
            Entree::AudioVide(t) => t,
        }
    }
    /// ligne de réglage (curseur) plutôt qu'une action ponctuelle
    fn reglage(self) -> bool {
        matches!(
            self,
            Entree::Volume
                | Entree::VolumeJeu
                | Entree::VolumeApp
                | Entree::Mango
                | Entree::Fps
                | Entree::Duree
                | Entree::Codec
                | Entree::Qualite
                | Entree::ShotFormat
                | Entree::ShotQualite
                | Entree::Reso
                | Entree::FpsRec
                | Entree::Curseur
                | Entree::AutoReplay
        )
    }
    /// Hauteur de la ligne : les réglages à curseur respirent (86), tout le
    /// reste tient sur une seule ligne (46) — catégories de l'accueil
    /// comprises : à 56 px, l'écart entre `AFFICHAGE`, `CAPTURE` et `SYSTEME`
    /// ne ressemblait à aucune autre ligne (constaté le 25/11/2026).
    fn hauteur(self) -> i32 {
        match self {
            Entree::Fenetre => 0,
            Entree::Titre(_) => 34,
            Entree::ScanEtat => 46,
            Entree::ScanTrouves => 40,
            Entree::ManettesRecherche => 40,
            Entree::ManettesMessage => 40,
            Entree::ManettesVide => 40,
            Entree::Manette(_) => 66,
            Entree::ManetteTitre => 66,
            Entree::ReseauMessage => 40,
            Entree::ReseauVide => 40,
            Entree::Filaire(_) | Entree::Wifi(_) => 66,
            Entree::AudioMessage => 40,
            Entree::AudioVide(_) => 40,
            Entree::AudioAppliTitre => 84,
            Entree::AudioSection(_) => 44,
            Entree::AudioSortie(_) | Entree::AudioEntree(_) | Entree::AudioAppli(_) => 66,
            Entree::Volume
            | Entree::VolumeJeu
            | Entree::VolumeApp
            | Entree::Mango
            | Entree::Fps
            | Entree::Duree
            | Entree::Qualite
            | Entree::Codec
            | Entree::ShotFormat
            | Entree::ShotQualite
            | Entree::Reso
            | Entree::FpsRec => 86,
            _ => 46,
        }
    }
    /// le curseur peut s'y poser : tout sauf un séparateur de section
    fn selectionnable(self) -> bool {
        !matches!(
            self,
            Entree::Titre(_)
                | Entree::ScanEtat
                | Entree::ScanTrouves
                | Entree::ManettesRecherche
                | Entree::ManettesMessage
                | Entree::ManettesVide
                | Entree::ManetteTitre
                | Entree::ReseauMessage
                | Entree::ReseauVide
                | Entree::AudioMessage
                | Entree::AudioAppliTitre
                | Entree::AudioSection(_)
                | Entree::AudioVide(_)
        )
    }
}

/// Jeton d'arbitrage des combos Home+direction.
///
/// Quand le panneau est ouvert, l'overlay tient le grab : c'est lui qui voit
/// le combo, puis il le relâche. Le déclencheur, qui lit le même node sans
/// grab, relit alors les mêmes appuis et rejouait l'action — double bip au
/// démarrage du replay, bascule d'enregistrement annulée dans la seconde
/// (constaté le 21/11/2026 : deux `replay.sh start` à la même seconde).
/// Le premier des deux à poser le jeton agit ; l'autre se tait. Au-delà de
/// 400 ms, c'est un nouvel appui : le jeton est repris.
fn combo_jeton() -> bool {
    let rt = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".to_string());
    let chemin = format!("{rt}/gablue/gpad-combo");
    for _ in 0..2 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&chemin)
        {
            Ok(mut f) => {
                let _ = f.write_all(format!("{}\n", std::process::id()).as_bytes());
                return true;
            }
            Err(_) => {
                let frais = std::fs::metadata(&chemin)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|d| d.as_millis() < 400);
                if frais {
                    return false;
                }
                let _ = std::fs::remove_file(&chemin);
            }
        }
    }
    true
}

/// Ce qu'on lance une fois le panneau retiré.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Apres {
    Record,
    Capture,
    /// sauvegarde du replay : après fermeture, pour ne pas se filmer
    Replay,
    /// Home+haut : démarre le buffer s'il est arrêté, sauvegarde le replay
    /// s'il tourne — après fermeture, pour ne pas se filmer.
    ReplayStart,
    /// Home+bas : arrête le buffer (le replay n'est plus exclusif de
    /// l'enregistrement : il se pilote comme une seconde piste).
    ReplayStop,
    /// menu console : redémarrer / éteindre (le panneau doit avoir disparu)
    Reboot,
    Eteindre,
    /// menu console : mise en veille (systemctl suspend), après fermeture
    Veille,
    /// menu console : déconnexion de la session (retour à l'écran de connexion)
    DeconnecterSession,
    /// menu système : passer à l'autre session (console ⇄ bureau)
    ModeJeu,
    ModeBureau,
    /// menu console : killthemall, après fermeture du menu
    ToutFermer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Up,
    Down,
    Left,
    Right,
    Accept,
    Cancel,
    /// L1 / R1 : page précédente (-1) / suivante (+1) — jamais le même sens
    Page(i32),
    /// L2/R2 : fenêtre précédente (-1) / suivante (+1)
    Cycle(i32),
}

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;
const BTN_SOUTH: u16 = 0x130;
const BTN_EAST: u16 = 0x131;
const BTN_WEST: u16 = 0x134;
const BTN_NORTH: u16 = 0x133;
const BTN_MODE: u16 = 0x13c;

/// Home maintenu = menu système. Même seuil que `HOME_LONG_MS` de `gpad-trigger` :
/// au-delà, le panneau latéral demande le menu système et se ferme ; en deçà,
/// un appui court ferme simplement le panneau (au relâchement).
const HOME_LONG_MS: u64 = 1200;

/// Bords du panneau laissés visibles sur la **première** image d'une
/// ouverture, avant le glissement depuis la droite (voir `ouvrir`). Plasma ne
/// libère pas les tampons d'une surface entièrement transparente (~9 s mesurés
/// le 25/11/2026) : sans ces quelques pixels opaques, la première image du
/// glissement ne serait jamais rendue et le panneau resterait invisible. Deux
/// pixels du bord ne se voient pas.
const ENTREE_SLIVER: i32 = 2;

/// Deux appuis d'un **même bouton** plus rapprochés que ça sont une seule
/// frappe. Une membrane qui rebondit (Croix usée) ou un rapport dupliqué du
/// pilote livrait deux `EV_KEY … 1` pour une pression : sur l'en-tête, le
/// premier ouvre la page FENÊTRE et le second **armait** `FERMER`, si bien que
/// la confirmation était déjà à l'écran (constaté à l'usage). Un vrai double
/// appui humain est ≥ 100 ms, un rebond < 25 ms : 80 ms sépare les deux.
const FRAPPE_MIN_MS: u64 = 80;

const BTN_TL: u16 = 0x136;
const BTN_TR: u16 = 0x137;
const BTN_TL2: u16 = 0x138;
const BTN_TR2: u16 = 0x139;
const BTN_SELECT: u16 = 0x13a;
const BTN_START: u16 = 0x13b;
const BTN_THUMBL: u16 = 0x13d;
const BTN_THUMBR: u16 = 0x13e;
const ABS_RX: u16 = 0x03;
const ABS_RY: u16 = 0x04;

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    sec: i64,
    usec: i64,
    type_: u16,
    code: u16,
    value: i32,
}

/* ============================ état ============================ */

/// Glissement du panneau : on anime la marge droite du layer surface
/// (layer-shell n'a pas d'animation, c'est nous qui la produisons).
struct Anim {
    start: Instant,
    dur: Duration,
    from: i32,
    to: i32,
}

/// Fondu d'ouverture / fermeture du **menu système** : le panneau latéral
/// glisse, le menu centré n'a pas de bord par lequel sortir — il s'efface.
struct Fondu {
    start: Instant,
    dur: Duration,
    de: f32,
    vers: f32,
}

struct ShmBuffer {
    buffer: wl_buffer::WlBuffer,
    ptr: *mut u8,
    len: usize,
}

/// Réseau Wi-Fi sécurisé inconnu dont on demande le mot de passe : le texte
/// saisi vit dans le clavier virtuel le temps de la saisie, puis part à nmcli.
struct InviteWifi {
    ssid: String,
    device: Option<String>,
}

struct App {
    qh: QueueHandle<App>,
    running: bool,
    // menu
    /// page ACCUEIL : fenêtre active et actions courantes
    accueil: Vec<Entree>,
    /// lignes de la catégorie ouverte (reconstruites à l'entrée et quand leur
    /// contenu change : `SAUVER REPLAY` n'existe que si le buffer tourne)
    cat_items: Vec<Entree>,
    /// réglages de capture (recorder.conf partagé avec gpad-rec)
    cap: capture::Conf,
    /// première ligne affichée d'une page à hauteurs variables (défilement)
    reg_top: usize,
    /// page applications (L1/R1)
    applis: Vec<Entree>,
    page: Page,
    selected: usize,
    status: String,
    nav_count: u32,
    // surface
    wl_surface: Option<wl_surface::WlSurface>,
    layer: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    configured: bool,
    /// panneau latéral (défaut) ou plein écran assombri
    side: bool,
    panel_w: i32,
    anim: Option<Anim>,
    /// Fondu en cours (menu système) et opacité courante du dessin (0..1).
    fondu: Option<Fondu>,
    opacite: f32,
    /// durée du fondu du menu système (banc : `PAD_FONDU_MS`)
    fondu_ms: u64,
    closing: bool,
    slid_in: bool,
    /// Mode résident (`--resident`) : le processus survit entre deux
    /// ouvertures. La surface reste mappée, transparente et hors écran, donc
    /// KWin ne l'anime plus à chaque ouverture (son animation d'ouverture n'a
    /// lieu qu'au map) et il n'y a plus d'`exec` à payer.
    resident: bool,
    /// panneau réellement à l'écran (faux au démarrage résident et entre deux
    /// ouvertures) : tout ce qui lit `/proc`, le gate ou la fenêtre active est
    /// coupé tant qu'il est faux.
    visible: bool,
    /// SIGTERM reçu : on sort après la fermeture, même en résident (sinon le
    /// processus resterait à l'écoute et systemd finirait par le tuer).
    quitter: bool,
    /// écoute des commandes du déclencheur (`--ipc <socket>`) : `open <node>
    /// <cibles…>`, `close`.
    ipc: Option<UnixListener>,
    /// chemin du socket (retiré à la sortie : pas de fichier mort à chaque
    /// redémarrage du service).
    ipc_path: Option<String>,
    /// chemin demandé par `--ipc`, écouté seulement une fois la surface prête.
    ipc_attente: Option<String>,
    /// menu système demandé pendant que Home était maintenu : on prévient le
    /// déclencheur **après** avoir rendu la manette, sinon il lance la console
    /// alors que notre `EVIOCGRAB` tient encore le node.
    voir_console: bool,
    /// relecture des réglages (volume, VRR, MangoHud, booster) demandée après
    /// la première image, pour ne pas retarder l'ouverture.
    a_rafraichir: bool,
    size: (i32, i32),
    shm: Option<wl_shm::WlShm>,
    // double buffering : dessine uniquement dans un buffer rendu par le compositeur
    buffers: Vec<ShmBuffer>,
    free: Vec<usize>,
    dirty: bool,
    // evdev
    pad: Option<OwnedFd>,
    pad_path: Option<String>,
    /// MAC si la manette qui pilote le panneau est en Bluetooth
    pad_bt: Option<String>,
    /// manette Sony : glyphes croix/rond au lieu de A/B
    pad_sony: bool,
    /// Home maintenu : les directions deviennent des combos, même panneau ouvert
    home_down: bool,
    /// Home maintenu a déjà demandé le menu système (une fois par appui)
    home_console: bool,
    /// pid du gpad-trigger qui nous a lancés (`GPAD_TRIGGER_PID`) : c'est lui qui
    /// ouvre le menu système, nous ne faisons que le prévenir
    declencheur: Option<i32>,
    home_at: Instant,
    /// action à lancer APRÈS la fermeture (le panneau ne doit pas être capturé)
    combo_apres: Option<Apres>,
    /// node de la manette mémorisé avant un relâchement du grab (replay)
    combo_node: Option<String>,
    /// mode souris actif (processus `gpad-mouse` vivant)
    mouse_active: bool,
    /// buffer de replay actif (gpu-screen-recorder lancé avec -r)
    replay_active: bool,
    /// limite d'attente après une bascule de replay : `replay.sh start` joue le
    /// bip puis lance le flatpak (et attend jusqu'à 4 s), `stop` envoie SIGINT
    /// et attend la sortie. Tant qu'elle n'est pas passée, la passe d'état
    /// d'une seconde ne contredit pas le choix de l'utilisateur — sans ça la
    /// ligne repassait « ARRET » le temps du démarrage avant de revenir
    /// « ACTIF » (constaté).
    replay_attente: Option<Instant>,
    /// VRR automatique actif sur les sorties capables (`vrr.sh get`)
    vrr_on: bool,
    /// VRR coupé le temps de l'overlay (il scintille sous Adaptive Sync) :
    /// restauré à la fermeture, jamais touché si l'utilisateur l'a laissé off.
    vrr_suspendu: bool,
    /// booster « premier plan » de Plasma actif (`booster.sh get`)
    booster_on: bool,
    /// page d'ouverture déjà choisie (une seule fois)
    page_initiale: bool,
    /// `--focus` (Home+bas) impose sa ligne : on ne la déplace pas
    focus_impose: bool,
    /// instant de démarrage : grâce pour attendre la première info de fenêtre
    depart: Instant,
    /// fenêtre active (dernier état reçu du script KWin)
    win: WinInfo,
    /// état partagé avec le service D-Bus (si KWin est joignable)
    win_etat: Option<Arc<Mutex<Partage>>>,
    /// pilotage KWin (scripts plein écran / info)
    kbus: Option<KBus>,
    /// Sorties Wayland connues par leur nom KWin (« DP-1 », « HDMI-A-1 »…) :
    /// layer-shell fige l'écran à la création de la surface, il faut donc
    /// pouvoir viser la bonne sortie (double écran → écran au focus).
    sorties: HashMap<String, wl_output::WlOutput>,
    /// nom de l'écran où vit la surface courante ("" = pas encore résolu)
    ecran: String,
    /// banc : marge posée sur la surface (`--test-margin`)
    test_margin: i32,
    /// nom de l'entrée irréversible armée (FERMER, déco BT, redémarrer,
    /// éteindre) : le second A exécute, bouger dans la liste désarme
    arme: Option<String>,
    /// début de l'enregistrement en cours (epoch, lu dans recorder.state)
    rec_start: Option<u64>,
    /// secondes écoulées affichées (n'anime le panneau que si ça change)
    rec_secs: u64,
    /// icône de la fenêtre active (None = pas d'icône trouvée)
    icone: Option<Icone>,
    /// identité (desktop|class) pour laquelle l'icône a été cherchée
    icone_cle: String,
    /// jeu publié par glauncher (`<cache>/running.txt`) : slug et PID du jeu
    jeu: Option<JeuActif>,
    /// un jeu est publié (`running.txt`, PID vivant) mais sa fenêtre n'est
    /// plus la fenêtre active : lanceur lancé sans lui, ou **fenêtre déjà
    /// détruite pendant une sortie lente** (Goat Sim 3 : 10-15 s de retries
    /// EOS après la fermeture de sa fenêtre). L'accueil console propose alors
    /// de forcer la fin du jeu au lieu d'une fermeture de fenêtre sans objet.
    jeu_publie: bool,
    /// logo du jeu actif, lu dans le cache de glauncher (jamais inventé :
    /// fichier absent = pas de bandeau)
    logo: Option<Icone>,
    /// chemin du logo chargé : évite de relire l'image à chaque tour
    logo_cle: String,
    /// vue « menu système » (Home maintenu) : petit panneau centré, pas de
    /// réglages — le drapeau CLI reste `--console`
    console: bool,
    /// session console (`GablueGaming`) : lue une fois depuis
    /// `XDG_SESSION_DESKTOP`/`XDG_CURRENT_DESKTOP`, jamais un réglage
    session_console: bool,
    /// scan Bluetooth manuel lancé depuis le menu système : tant qu'il tourne,
    /// le menu ne peut pas être quitté (seules l'arrêt manuel ou la connexion
    /// d'une manette le libèrent).
    scan_actif: bool,
    /// scan manuel terminé par la connexion d'une manette : succès affiché
    /// brièvement, puis fermeture automatique du menu.
    scan_succes: Option<Instant>,
    /// pid du helper `gpad --bt-scan --manual` lancé par ce menu.
    scan_pid: Option<u32>,
    /// dernier état lu dans le fichier partagé du scan Bluetooth.
    scan_etat: Option<btscan::EtatScan>,
    /// horodatage de la dernière lecture du fichier d'état du scan.
    scan_vu_at: Instant,
    /// lancement du helper manuel : délai de grâce avant de le dire mort.
    scan_demarre: Instant,
    /* ---------- appairage Bluetooth manuel (page MANETTES) ---------- */
    /// lignes de la page courante (MANETTES ou MANETTE choisie)
    manettes_items: Vec<Entree>,
    /// inventaire filtré aux manettes (connectées, appairées, repérées)
    manettes_appareils: Vec<gablue_pads::Appareil>,
    /// recherche + association continue en cours (helper `--bt-scan --manual`)
    manettes_scan_en_cours: bool,
    /// PID du helper de la page MANETTES (`None` hors recherche)
    manettes_scan_pid: Option<u32>,
    /// dernier état publié par le helper de la page MANETTES
    manettes_scan_etat: Option<btscan::EtatScan>,
    /// lancement du helper de la page MANETTES : délai de grâce avant de le
    /// dire mort s'il n'écrit encore aucun état
    manettes_scan_demarre: Instant,
    /// dernière lecture (throttlée) du fichier d'état du helper
    manettes_scan_vu: Instant,
    /// inventaire BlueZ en cours (annulable à la sortie de la page)
    manettes_inventaire: Option<gablue_pads::Travail>,
    /// action BlueZ en cours (appairage/connexion/déconnexion/oubli)
    manettes_action: Option<gablue_pads::Travail>,
    /// (MAC, étape) de l'action en cours
    manettes_occupe: Option<(String, String)>,
    /// dernier message affiché dans la page (texte, erreur)
    manettes_message: Option<(String, bool)>,
    /// MAC de la manette ouverte dans la page MANETTE (actions)
    manettes_mac: Option<String>,
    /// canal des évènements Bluetooth (fils de fond → boucle principale)
    manettes_tx: std::sync::mpsc::Sender<gablue_pads::Evenement>,
    manettes_rx: std::sync::mpsc::Receiver<gablue_pads::Evenement>,
    /* ---------- page RESEAU : filaire / Wi-Fi via nmcli ---------- */
    /// lignes de la page RESEAU
    reseau_items: Vec<Entree>,
    /// dernière photographie cohérente du réseau (filaire, Wi-Fi, réseaux)
    reseau_instantane: Option<network::Instantane>,
    /// lecture/scan en cours (une passe à la fois)
    reseau_lecture: bool,
    /// action en cours (cible, étape lisible) : une seule à la fois
    reseau_occupe: Option<(String, String)>,
    /// dernier message affiché dans la page (texte, erreur)
    reseau_message: Option<(String, bool)>,
    /// saisie du mot de passe Wi-Fi en cours, s'il y en a une
    reseau_invite: Option<InviteWifi>,
    /// canal des évènements réseau (fils de fond → boucle principale)
    reseau_tx: std::sync::mpsc::Sender<network::Evenement>,
    reseau_rx: std::sync::mpsc::Receiver<network::Evenement>,
    /* ---------- page AUDIO : sorties, entrées et applications ---------- */
    /// lignes de la page AUDIO (ou du choix de sortie d'une application)
    audio_items: Vec<Entree>,
    /// dernière photographie audio (sorties, entrées, flux applicatifs)
    audio_instantane: Option<audio::InstantaneAudio>,
    /// applications regroupées par nom pour le routage
    audio_groupes: Vec<audio::GroupeApplication>,
    /// message d'étape, de succès ou d'erreur audio
    audio_message: Option<(String, bool)>,
    /// application dont on choisit la sortie (page AudioAppli)
    audio_appli_nom: Option<String>,
    /// mode `--attente <fichier>` : overlay d'état du scan automatique (mode
    /// jeu sans manette), sans grab ni navigation.
    attente: bool,
    attente_chemin: Option<std::path::PathBuf>,
    /// dernière application lancée : un appui répété pendant le démarrage ne
    /// doit pas ouvrir une seconde instance
    derniere_appli: Option<(String, Instant)>,
    /// nom D-Bus de CETTE instance (`org.gablue.Win.p<pid>`) : deux overlays
    /// peuvent coexister (celui de gpad-trigger et un de banc), sans se voler
    /// le service ni les scripts KWin
    bus: String,
    /// suffixe des scripts KWin (`gablue-wininfo-<pid>`)
    inst: String,
    /// compteur : chaque script KWin reçoit un nom de plugin UNIQUE (voir
    /// `KBus::lancer_nomme` : réutiliser un nom rend l'ancien script)
    seq: u64,
    /// noms de plugins KWin chargés, à décharger à la sortie
    plugins: Vec<String>,
    /// première ligne affichée de la page « fenêtres » (défilement)
    fen_top: usize,
    /// page d'où l'on a ouvert la liste des fenêtres : `B` et l'activation y
    /// reviennent (la liste est un aller-retour, pas une destination)
    fen_retour: Page,
    /// page d'où l'on a ouvert la page « fenêtre active » (retour par B)
    fen_page_retour: Page,
    /// icônes des fenêtres listées, par `desktop|class`
    icones: HashMap<String, Option<Icone>>,
    /// fenêtres proposées par la page « fenêtres »
    fenetres: Vec<Fenetre>,
    /// entrées de la page « fenêtres » (miroir de `fenetres`)
    fen_items: Vec<Entree>,
    /// entrées de la page « fenêtre active » : fermer / plein écran / choisir
    fen_menu: Vec<Entree>,
    stick_x_latched: bool,
    stick_y_latched: bool,
    /// état physique des boutons d'action, par code `EV_KEY` : un appui ne
    /// compte qu'après le relâchement du même bouton (voir `FRAPPE_MIN_MS`)
    touches_tenues: [bool; 0x140],
    /// (code, instant) de la dernière frappe retenue : jette le rebond
    derniere_frappe: Option<(u16, Instant)>,
    /// plage réelle des axes du stick (EVIOCGABS) : les seuils en dépendent
    abs_x: (i32, i32),
    abs_y: (i32, i32),
    /// sticks droits : déplacement du clavier virtuel
    abs_rx: (i32, i32),
    abs_ry: (i32, i32),
    fps_idx: usize,
    /// limite fps hors crans (posée à la main ou par Gablue Manager) : affichée
    /// telle quelle, sinon le curseur afficherait un cran qui n'est pas le vrai
    fps_reel: Option<i32>,
    mh_idx: usize,
    /// position dans REPR_OPTS (30 s par défaut)
    repr_idx: usize,
    vol: i32,
    /// sortie muette (A sur la ligne VOLUME GENERAL bascule)
    vol_mute: bool,
    /// flux audio du jeu en cours et d'une application compagne, s'ils
    /// existent : chacun a son propre volume, indépendant du général
    son_jeu: Option<audio::Flux>,
    son_app: Option<audio::Flux>,
    /// fenêtre de l'application compagne et du jeu, pour le sélecteur
    /// (rafraîchies à l'entrée de la catégorie FENETRES)
    bascule_app: Option<Fenetre>,
    bascule_jeu: Option<Fenetre>,
    /// fenêtre de **glauncher** quand elle existe : sans jeu, c'est la cible
    /// du retour depuis une application compagne (`BASCULER SUR GLAUNCHER`)
    bascule_launcher: Option<Fenetre>,
    /// l'application compagne a le focus (donc le sélecteur propose le jeu)
    bascule_sur_app: bool,
    /// le son du jeu est en sourdine parce qu'on est passé à l'app : il doit
    /// être rendu au retour, même si l'app a disparu entre-temps
    jeu_muet: bool,
    // diagnostic du canal : qui lit encore la manette pendant l'overlay
    evdev_node: Option<String>,
    hidraw_node: Option<String>,
    /// rafraîchissement de l'état de l'enregistreur (badge du menu)
    last_scan: Instant,
    // gate BPF : socket du démon + état (coupe hidraw/js pendant le menu)
    gate_sock: Option<String>,
    gate_nodes: usize,
    gate_on: bool,
    /// durée du glissement en ms ; 0 = défauts (180 entrée / 140 sortie)
    slide_ms: u64,
    /// enregistreur actif (état publié par la socket de `gpad-rec`)
    rec_active: bool,
    /// fichier de l'enregistrement en cours (donné par le démon)
    rec_fichier: String,
    /// un réglage écrit attend la fin de l'enregistrement pour s'appliquer
    rec_pending: bool,
    /// décalage horizontal du panneau en pixels : les marges layer-shell
    /// négatives sont ignorées par KWin (mesuré), donc on décale le DESSIN.
    off: i32,
    /// changement de page en cours : (ancienne, nouvelle, départ, sens)
    pdep: Option<(Page, Page, Instant, i32)>,
    /// prochaine tentative de (re)chargement de `wininfo.js` alors que le
    /// résident est caché et n'a encore reçu aucun `Info` (KWin redémarré, ou
    /// script jamais chargé). `None` = jamais tenté.
    kwin_retry_at: Option<Instant>,
    /// plugin de la dernière tentative de relance de `wininfo.js` : déchargé
    /// avant la suivante, sinon un KWin muet accumulerait un script/minute.
    kwin_retry_plugin: Option<String>,
    /// fermeture automatique après inactivité manette (0 = jamais)
    inactivite: Duration,
    /* ---------- clavier virtuel (commandes `kbd` de l'IPC) ---------- */
    /// handles wayland, gardés pour créer la surface du clavier à la demande
    compositor: Option<wl_compositor::WlCompositor>,
    layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
    /// table + sélection + injection : reste alloué après fermeture (le
    /// clavier uinput est créé une fois par session)
    clavier: Option<clavier::Clavier>,
    kbd_surface: Option<wl_surface::WlSurface>,
    kbd_layer: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    kbd_buffers: Vec<ShmBuffer>,
    kbd_free: Vec<usize>,
    /// taille logique de l'écran, apprise par une sonde plein écran (une seule
    /// fois) : c'est elle qui borne la position du panneau
    kbd_ecran: (i32, i32),
    /// `kbd_size` = taille du tampon = taille du panneau (jamais l'écran :
    /// KWin reconvertit toute l'image à chaque tampon, 14 Mo en 1440p)
    kbd_size: (i32, i32),
    kbd_configured: bool,
    kbd_dirty: bool,
    /// un déplacement attend son `flush` (sinon la marge reste dans le tampon
    /// d'envoi jusqu'au prochain évènement)
    kbd_bouge: bool,
    /// le clavier est ouvert (la manette pilote les touches, pas le menu)
    kbd_ouvert: bool,
    /// clavier ouvert en saisie interne (mot de passe réseau) : les touches
    /// composent un texte pour l'overlay au lieu de frapper la fenêtre active
    kbd_saisie: bool,
    /// titre affiché par le clavier pendant la saisie
    kbd_saisie_titre: String,
    ///Horodatage du dernier pas fait au **stick** : un stick qui repasse vite
    /// le seuil ne doit pas produire deux pas (sauts de 2-3 lignes, constaté)
    derniere_nav: Instant,
    /// dernier événement manette retenu (n'importe lequel, même ignoré)
    derniere_activite: Instant,
    /// style visuel courant (index dans `STYLE_KEYS`) et sa palette
    style_idx: usize,
    th: Theme,
    /// police TTF du style MODERNE (None = bitmap 5×7 de RETRO)
    police: Option<fontdue::Font>,
    /// glyphes de manette (famille du pad connecté), chargés au premier
    /// dessin en MODERNE
    glyphes: Vec<(&'static str, Icone)>,
}

/// Desktop (id `.desktop`) d'une application du menu : sert à retrouver son
/// icône. Vaut mieux que le nom du menu, qui n'a aucun rapport.
fn desktop_appli(nom: &str) -> &'static str {
    match nom {
        "GLAUNCHER" => "glauncher",
        "EMULATIONSTATION" => "esde",
        "STEAM" => "com.valvesoftware.Steam",
        "YOUTUBE" => "rocks.shy.VacuumTube",
        "GABLUE TV" => "gablue-tv",
        "JELLYFIN" => "org.jellyfin.JellyfinDesktop",
        _ => "",
    }
}

/// Classes / desktopFileName par lesquels reconnaître la fenêtre d'une appli du
/// menu (minuscules, testés en sous-chaîne). Une appli absente d'ici n'a pas
/// d'activation possible : son script est toujours lancé.
///
/// **Steam n'est pas dans cette table** : sa comparaison est exacte et vit dans
/// `appli_correspond` (`steam_app_<appid>` est un jeu, pas le client).
fn motifs_appli(nom: &str) -> &'static [&'static str] {
    match nom {
        "GLAUNCHER" => &["glauncher"],
        "EMULATIONSTATION" => &["esde", "es-de", "emulationstation"],
        "YOUTUBE" => &["vacuumtube"],
        "GABLUE TV" => &["tvqt", "gablue_tv", "gablue-tv"],
        "JELLYFIN" => &["jellyfin"],
        _ => &[],
    }
}

/// Nom court d'une application compagne, pour un libellé dynamique
/// (`FERMER YOUTUBE`, `FERMER GABLUE TV`, `FERMER JELLYFIN`). `None` pour une
/// application inconnue : la ligne garde alors `FERMER L'APPLICATION`.
fn nom_compagne_fenetre(class: &str, desktop: &str, caption: &str) -> Option<&'static str> {
    let texte = format!("{class} {desktop} {caption}").to_lowercase();
    let contient = |motifs: &[&str]| motifs.iter().any(|motif| texte.contains(motif));
    if contient(&["vacuumtube", "youtube"]) {
        Some("YOUTUBE")
    } else if contient(&["tvqt", "gablue_tv", "gablue-tv", "gablue tv"]) {
        Some("GABLUE TV")
    } else if contient(&["jellyfin"]) {
        Some("JELLYFIN")
    } else {
        None
    }
}

/// Ce qu'un événement bouton devient : une frappe neuve (agir), ou la raison
/// pour laquelle c'est la **même** pression physique que la précédente.
#[derive(Debug, PartialEq, Eq)]
enum Frappe {
    Neuve,
    /// `value 1` sans relâchement entre les deux : rapport dupliqué
    DejaTenue,
    /// deux impulsions trop rapprochées : rebond de membrane
    Rebond,
}

/// Une frappe d'action est-elle neuve ? `tenues` et `derniere` portent l'état
/// d'un événement à l'autre (voir `App::touches_tenues`).
///
/// Un appui ne compte qu'**après le relâchement** du même bouton, et jamais
/// deux fois d'affilée en moins de `FRAPPE_MIN_MS`. Les relâchements (`value 0`)
/// passent toujours, de même que les valeurs qui ne sont pas des appuis
/// (`value 2`, l'autorépétition, déjà ignorée par la table d'actions).
fn frappe_nouvelle(
    tenues: &mut [bool; 0x140],
    derniere: &mut Option<(u16, Instant)>,
    code: u16,
    valeur: i32,
    quand: Instant,
) -> Frappe {
    let i = code as usize;
    if i >= tenues.len() {
        return Frappe::Neuve;
    }
    match valeur {
        1 => {
            let tenu = tenues[i];
            tenues[i] = true;
            let rebond = derniere.is_some_and(|(c, t)| {
                c == code
                    && quand.saturating_duration_since(t) < Duration::from_millis(FRAPPE_MIN_MS)
            });
            if tenu {
                Frappe::DejaTenue
            } else if rebond {
                Frappe::Rebond
            } else {
                *derniere = Some((code, quand));
                Frappe::Neuve
            }
        }
        0 => {
            tenues[i] = false;
            Frappe::Neuve
        }
        _ => Frappe::Neuve,
    }
}

/// Entrées qui exigent un second appui : on ne déconnecte pas, ne redémarre
/// pas et n'éteint pas sur un appui malheureux.
fn demande_confirmation(nom: &str) -> bool {
    matches!(
        nom,
        "FERMER"
            | "FERMER LE JEU"
            | "FERMER L'APPLICATION"
            | "DECONNECTER LA MANETTE"
            | "MODE JEU"
            | "MODE BUREAU"
            | "FERMER LA SESSION"
            | "REDEMARRER"
            | "ETEINDRE"
            | "TOUT FERMER"
            | FORCER_FERMETURE
            | "RELANCER LE JEU"
    )
}

/// PIDs descendants de `racine`, profondeur d'abord, lus dans
/// `/proc/<pid>/task/<pid>/children` (pas de scan complet de /proc, et le
/// noyau répond en O(1) par processus).
fn descendants(racine: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut pile = vec![racine];
    while let Some(pid) = pile.pop() {
        // **Tous les threads** du processus : un fork part souvent d'un thread
        // (WebEngine d'une appli flatpak, Wine), et `/proc/<pid>/task/<pid>/
        // children` ne liste que les enfants du thread principal — le
        // sous-processus cherché restait invisible.
        let dossier = format!("/proc/{pid}/task");
        let Ok(taches) = std::fs::read_dir(&dossier) else {
            continue;
        };
        let mut enfants = Vec::new();
        for tache in taches.flatten() {
            let chemin = std::path::Path::new(&dossier)
                .join(tache.file_name())
                .join("children");
            let Ok(txt) = std::fs::read_to_string(chemin) else {
                continue;
            };
            for tok in txt.split_whitespace() {
                if let Ok(c) = tok.parse::<i32>() {
                    enfants.push(c);
                }
            }
        }
        for c in enfants {
            out.push(c);
            pile.push(c);
        }
    }
    out
}

/// Ligne de commande d'un processus (`/proc/<pid>/cmdline`, NUL → espaces).
fn cmdline_pid(pid: i32) -> String {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|octets| String::from_utf8_lossy(&octets).replace('\0', " "))
        .unwrap_or_default()
}

/// Ce qu'un PID publié par un lanceur désigne, du point de vue d'une
/// fermeture forcée. Le script de lancement sait terminer SON jeu et démonter
/// SON paquet — c'est lui qu'on signale quand il le sait ; sinon on tue le jeu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lanceur {
    /// `gwine` : son trap SIGTERM tue l'arbre Wine, les processus reparentés à
    /// systemd (par `WINEPREFIX`) et démonte le `.wgp`. Il n'y a donc rien à
    /// tuer soi-même — un `bwrap` tué laisserait ses enfants vivants.
    Gwine,
    /// `lgplaunch` : aucun trap sur TERM (bash n'exécute pas son trap EXIT en
    /// mourant d'un signal) — on tue ses enfants, il poursuit sa sortie
    /// normale et démonte le `.lgp`.
    Lgplaunch,
}

/// Reconnaît le script de lancement parmi les PID publiés. Les pids d'un
/// `running.txt` sont ceux du jeu **et** du lanceur (`$$`) ; `glauncher`, lui,
/// ne publie que les PID du jeu.
fn classer_pid(pid: i32) -> Option<Lanceur> {
    let cmdline = cmdline_pid(pid);
    let est = |mot: &str, quoi: &str| mot == quoi || mot.ends_with(&format!("/{quoi}"));
    if cmdline.split_whitespace().any(|mot| est(mot, "gwine")) {
        return Some(Lanceur::Gwine);
    }
    if cmdline.split_whitespace().any(|mot| est(mot, "lgplaunch")) {
        return Some(Lanceur::Lgplaunch);
    }
    None
}

/// Arrête un jeu publié **comme l'action fermer le jeu** (mêmes signaux :
/// SIGTERM au lanceur gwine, enfants de lgplaunch tués, arbre des PID sinon).
/// Renvoie le nombre de signaux partis et les PID à attendre avant de
/// relancer le même jeu (le lanceur doit avoir démonté son paquet).
fn arreter_jeu(jeu: &JeuActif) -> (usize, Vec<i32>) {
    let mut faits = 0;
    let mut attendre: Vec<i32> = jeu.pids.iter().copied().filter(|p| *p > 1).collect();
    let lanceur = jeu
        .pids
        .iter()
        .find_map(|pid| classer_pid(*pid).map(|sorte| (*pid, sorte)));
    match lanceur {
        Some((pid, Lanceur::Gwine)) => {
            attendre.push(pid);
            if unsafe { libc::kill(pid, libc::SIGTERM) } == 0 {
                faits += 1;
            }
        }
        Some((pid, Lanceur::Lgplaunch)) => {
            attendre.push(pid);
            // enfants d'abord (le jeu, puis ses sous-processus) — sauf
            // `squashfuse`, qui tient le montage du pack : c'est le launcher
            // qui le démonte proprement en sortant
            for p in descendants(pid).iter().rev() {
                if cmdline_pid(*p).contains("squashfuse") {
                    continue;
                }
                if unsafe { libc::kill(*p, libc::SIGKILL) } == 0 {
                    faits += 1;
                }
            }
        }
        None => {
            for pid in &jeu.pids {
                if *pid <= 1 {
                    continue;
                }
                for p in descendants(*pid).iter().rev() {
                    if unsafe { libc::kill(*p, libc::SIGKILL) } == 0 {
                        faits += 1;
                    }
                }
                if unsafe { libc::kill(*pid, libc::SIGKILL) } == 0 {
                    faits += 1;
                }
            }
            // même précaution que la fermeture d'une fenêtre : un débogueur
            // Wine orphelin garderait le wineserver en vie
            tuer_winedbg_orphelins();
        }
    }
    attendre.sort_unstable();
    attendre.dedup();
    (faits, attendre)
}

/// Ligne de commande d'un processus en arguments séparés (NUL → liste).
fn argv_pid(pid: i32) -> Vec<String> {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|brut| {
            brut.split(|octet| *octet == 0)
                .filter(|arg| !arg.is_empty())
                .map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Commande complète de relance du jeu : programme et arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CommandeRelance {
    programme: String,
    args: Vec<String>,
}

fn est_programme(arg: &str, nom: &str) -> bool {
    arg == nom || arg.ends_with(&format!("/{nom}"))
}

/// Extrait la commande de lancement d'une cmdline de processus : lanceur
/// gwine/lgplaunch (avec ses options et son paquet) ou `gablue-steam-run --
/// <commande…>` (jeu Steam déclaré). Pure, testée.
fn commande_dans_argv(argv: &[String]) -> Option<CommandeRelance> {
    for (i, token) in argv.iter().enumerate() {
        if est_programme(token, "gwine") || est_programme(token, "lgplaunch") {
            return Some(CommandeRelance {
                programme: token.clone(),
                args: argv[i + 1..].to_vec(),
            });
        }
        if est_programme(token, "gablue-steam-run") {
            let apres = &argv[i + 1..];
            if let Some(j) = apres.iter().position(|arg| arg == "--") {
                let debut = i + 1 + j + 1;
                if debut < argv.len() {
                    return Some(CommandeRelance {
                        programme: argv[debut].clone(),
                        args: argv[debut + 1..].to_vec(),
                    });
                }
            }
        }
    }
    None
}

/// Chemin du paquet `.wgp`/`.lgp` d'un jeu publié : celui publié par
/// gwine/lgplaunch, sinon lu dans l'environnement (`GWINE_WGP_FILE`,
/// `LGPACK_FILE`) ou la cmdline d'un PID publié (publication glauncher).
fn paquet_du_jeu(jeu: &JeuActif) -> Option<String> {
    if !jeu.paquet.is_empty() {
        return Some(jeu.paquet.clone());
    }
    for pid in &jeu.pids {
        if let Some(paquet) = paquet_du_processus(*pid) {
            return Some(paquet);
        }
        for arg in argv_pid(*pid) {
            if (arg.ends_with(".wgp") || arg.ends_with(".lgp"))
                && std::path::Path::new(&arg).is_file()
            {
                return Some(arg);
            }
        }
    }
    None
}

/// Commande de relance du jeu : passe par `glauncher --launch <paquet>` quand
/// le paquet est connu (mêmes options du jeu, plein écran KWin et publication
/// `running.txt` que le lanceur normal), sinon rejoue la cmdline du lanceur
/// (gwine/lgplaunch direct ou jeu Steam déclaré).
fn commande_relance_pour(jeu: &JeuActif, glauncher: Option<&str>) -> Option<CommandeRelance> {
    if let Some(paquet) = paquet_du_jeu(jeu) {
        let chemin = std::path::Path::new(&paquet);
        let ext = chemin
            .extension()
            .map(|ext| ext.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "wgp" | "lgp")
            && chemin.is_file()
            && let Some(glauncher) = glauncher
        {
            return Some(CommandeRelance {
                programme: glauncher.to_string(),
                args: vec!["--launch".to_string(), paquet],
            });
        }
    }
    for pid in &jeu.pids {
        if let Some(commande) = commande_dans_argv(&argv_pid(*pid)) {
            return Some(commande);
        }
    }
    None
}

/// Extension d'un paquet de jeu : `.wgp` (gwine) ou `.lgp` (lgplaunch).
fn est_paquet_wgp_lgp(chemin: &str) -> bool {
    let chemin = chemin.trim();
    if chemin.is_empty() {
        return false;
    }
    std::path::Path::new(chemin)
        .extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
        .is_some_and(|ext| ext == "wgp" || ext == "lgp")
}

/// Le jeu publié est-il une application `.wgp`/`.lgp` (gwine/lgplaunch) ?
/// Sert à proposer `RELANCER LE JEU` sous `FERMER` dans la page FENETRE du
/// bureau ; les autres applications publiées (jeu Steam déclaré, etc.) ne
/// sont pas visées.
fn jeu_relancable_wgp_lgp(jeu: &JeuActif) -> bool {
    if paquet_du_jeu(jeu).is_some_and(|paquet| est_paquet_wgp_lgp(&paquet)) {
        return true;
    }
    for pid in &jeu.pids {
        if let Some(commande) = commande_dans_argv(&argv_pid(*pid)) {
            if est_programme(&commande.programme, "gwine")
                || est_programme(&commande.programme, "lgplaunch")
            {
                return commande.args.iter().any(|arg| est_paquet_wgp_lgp(arg));
            }
        }
    }
    false
}

/// Lance le script de relance détaché : il attend la mort des PID (lanceur qui
/// démonte le paquet), puis relance la commande dans une portée systemd.
fn lancer_relance(pids: &[i32], commande: &CommandeRelance) -> std::io::Result<()> {
    let scripts = std::env::var("SCRIPTS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("/usr/libexec/gablue-pad/scripts"));
    let script = scripts.join("relancer-jeu");
    let mut cmd = std::process::Command::new(script);
    for pid in pids {
        cmd.arg(pid.to_string());
    }
    cmd.arg("--")
        .arg(&commande.programme)
        .args(&commande.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    cmd.spawn().map(|_| ())
}

/// Débogueurs Wine **orphelins** (jeu planté, puis son processus disparu) :
/// reparentés à systemd, aucune fenêtre ne permet de les viser. Tant qu'un
/// seul vit, le wineserver reste en vie et le lancement suivant rejoint une
/// session morte (« Mode joiner »), d'où un jeu qui refuse de démarrer.
/// Restreint à `ppid == 1` et au seul nom `winedbg` : le débogueur d'un autre
/// jeu encore en cours garde son parent et n'est pas touché.
fn tuer_winedbg_orphelins() {
    let Ok(entrees) = std::fs::read_dir("/proc") else {
        return;
    };
    for entree in entrees.flatten() {
        let Some(pid) = entree
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<i32>().ok())
        else {
            continue;
        };
        let Ok(cmdline) = std::fs::read(entree.path().join("cmdline")) else {
            continue;
        };
        let Some(argv0) = cmdline.split(|b| *b == 0).next() else {
            continue;
        };
        let argv0 = String::from_utf8_lossy(argv0);
        let Some(nom) = std::path::Path::new(argv0.as_ref()).file_name() else {
            continue;
        };
        if nom != "winedbg" {
            continue;
        }
        // stat : « pid (comm) state ppid … » — champs après la dernière ')'
        let Ok(stat) = std::fs::read_to_string(entree.path().join("stat")) else {
            continue;
        };
        let ppid = stat
            .rsplit_once(')')
            .and_then(|(_, reste)| reste.split_whitespace().nth(1))
            .and_then(|s| s.parse::<i32>().ok());
        if ppid == Some(1) {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            println!("WINEDBG orphelin {pid} tue");
        }
    }
}

/// `systemctl <action>` (redémarrer / éteindre / mettre en veille).
/// `REBOOT`/`POWEROFF`/`SUSPEND` permettent de remplacer la commande : le banc
/// ne doit JAMAIS éteindre ni endormir la machine.
fn lancer_systeme(var: &str, action: &str) {
    let prog = std::env::var(var).unwrap_or_else(|_| "/usr/bin/systemctl".to_string());
    let mut c = std::process::Command::new(&prog);
    if prog.ends_with("systemctl") {
        c.arg(action);
    }
    match c.spawn() {
        Ok(_) => println!("SYSTEME {action}"),
        Err(e) => eprintln!("SYSTEME {action}: {e}"),
    }
}

/// Déconnexion de la session (« fermer la session », retour à l'écran de
/// connexion). Le service KDE ferme les applications proprement (Plasma 6,
/// `org.kde.Shutdown`) ; à défaut, logind termine la session du poste.
/// `LOGOUT` remplace la commande : le banc ne doit JAMAIS déconnecter.
fn lancer_deconnexion() {
    if let Ok(p) = std::env::var("LOGOUT") {
        match std::process::Command::new(&p).spawn() {
            Ok(_) => println!("SYSTEME logout ({p})"),
            Err(e) => eprintln!("SYSTEME logout {p}: {e}"),
        }
        return;
    }
    let qdbus = ["/usr/bin/qdbus6", "/usr/bin/qdbus"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists());
    if let Some(q) = qdbus {
        match std::process::Command::new(q)
            .args(["org.kde.Shutdown", "/Shutdown", "org.kde.Shutdown.logout"])
            .spawn()
        {
            Ok(_) => {
                println!("SYSTEME logout (org.kde.Shutdown)");
                return;
            }
            Err(e) => eprintln!("SYSTEME logout {q}: {e}"),
        }
    }
    match std::env::var("XDG_SESSION_ID") {
        Ok(id) if !id.is_empty() => match std::process::Command::new("/usr/bin/loginctl")
            .args(["terminate-session", &id])
            .spawn()
        {
            Ok(_) => println!("SYSTEME logout (loginctl {id})"),
            Err(e) => eprintln!("SYSTEME logout loginctl: {e}"),
        },
        _ => eprintln!("SYSTEME logout: ni qdbus ni XDG_SESSION_ID"),
    }
}

/// Configuration d'autologin écrite par `gablue-session-mode` : un `User=`
/// renseigné signifie qu'une déconnexion relancerait la même session.
/// Le fichier existe PRESQUE TOUJOURS depuis le 27/11/2026 (il porte la
/// session effective, réécrite au démarrage depuis le défaut) : la seule
/// présence ne prouve donc plus rien — en mode « écran de connexion » il est
/// présent avec `User=` vide, exprès (cela écrase l'autologin de
/// `99-plasma-setup.conf`).
const AUTOLOGIN: &str = "/etc/plasmalogin.conf.d/zz-gablue-session.conf";

fn autologin_arme_dans(chemin: &std::path::Path) -> bool {
    let Ok(texte) = std::fs::read_to_string(chemin) else {
        return false;
    };
    texte.lines().any(|l| {
        let Some(valeur) = l.trim().strip_prefix("User=") else {
            return false;
        };
        !valeur.trim().is_empty()
    })
}

fn autologin_arme() -> bool {
    autologin_arme_dans(std::path::Path::new(AUTOLOGIN))
}

/// Bascule de session (`console`, `bureau`, `greeter`). Le helper écrit dans
/// /etc et redémarre le gestionnaire de connexion : il tourne en root via
/// pkexec, la règle polkit de l'image l'autorisant pour le groupe wheel sans
/// mot de passe. `GABLUE_SESSION_MODE` remplace la commande — le banc ne doit
/// JAMAIS changer de session.
fn lancer_mode(mode: &str) {
    let mut c = match std::env::var("GABLUE_SESSION_MODE") {
        Ok(prog) => {
            let mut c = std::process::Command::new(prog);
            c.arg(mode);
            c
        }
        Err(_) => {
            let mut c = std::process::Command::new("/usr/bin/pkexec");
            c.arg("/usr/libexec/gablue-session-mode").arg(mode);
            c
        }
    };
    match c.spawn() {
        Ok(_) => println!("SYSTEME mode {mode}"),
        Err(e) => eprintln!("SYSTEME mode {mode}: {e}"),
    }
}

/// Durée d'enregistrement : `MM:SS`, puis `H:MM:SS` au-delà de l'heure.
fn chrono(secs: u64) -> String {
    let (h, m, sec) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m:02}:{sec:02}")
    }
}

impl App {
    fn new(qh: QueueHandle<App>) -> Self {
        // lue avant la première liste : l'accueil en dépend (basculer de plein
        // écran n'existe qu'au bureau)
        let session_console = session_console();
        let (manettes_tx, manettes_rx) = std::sync::mpsc::channel();
        let (reseau_tx, reseau_rx) = std::sync::mpsc::channel();
        Self {
            qh,
            running: true,
            // ACCUEIL : les gestes du quotidien à plat, puis trois catégories
            // de réglages (une page seulement si le domaine en vaut une)
            accueil: accueil_items(Dispo {
                console: session_console,
                ..Dispo::default()
            }),
            cat_items: Vec::new(),
            cap: capture::Conf::lire(),
            reg_top: 0,
            applis: Vec::new(),
            page: Page::Accueil,
            selected: 0,
            status: "PRET".to_string(),
            nav_count: 0,
            wl_surface: None,
            layer: None,
            configured: false,
            side: true,
            panel_w: 480,
            anim: None,
            fondu: None,
            opacite: 1.0,
            fondu_ms: 320,
            closing: false,
            slid_in: false,
            resident: false,
            visible: true,
            quitter: false,
            ipc: None,
            ipc_path: None,
            ipc_attente: None,
            voir_console: false,
            a_rafraichir: false,
            size: (0, 0),
            shm: None,
            buffers: Vec::new(),
            free: Vec::new(),
            dirty: true,
            pad: None,
            pad_path: None,
            pad_bt: None,
            pad_sony: false,
            home_down: false,
            home_console: false,
            declencheur: std::env::var("GPAD_TRIGGER_PID")
                .ok()
                .and_then(|s| s.parse::<i32>().ok()),
            home_at: Instant::now(),
            combo_apres: None,
            combo_node: None,
            mouse_active: false,
            replay_active: false,
            replay_attente: None,
            vrr_on: false,
            vrr_suspendu: false,
            booster_on: false,
            page_initiale: false,
            focus_impose: false,
            depart: Instant::now(),
            win: WinInfo::default(),
            win_etat: None,
            kbus: None,
            sorties: HashMap::new(),
            ecran: String::new(),
            test_margin: 0,
            arme: None,
            rec_start: None,
            rec_secs: 0,
            icone: None,
            icone_cle: String::new(),
            jeu: None,
            jeu_publie: false,
            logo: None,
            logo_cle: String::new(),
            console: false,
            session_console,
            scan_actif: false,
            scan_succes: None,
            scan_pid: None,
            scan_etat: None,
            scan_vu_at: Instant::now(),
            scan_demarre: Instant::now(),
            manettes_items: Vec::new(),
            manettes_appareils: Vec::new(),
            manettes_scan_en_cours: false,
            manettes_scan_pid: None,
            manettes_scan_etat: None,
            manettes_scan_demarre: Instant::now(),
            manettes_scan_vu: Instant::now(),
            manettes_inventaire: None,
            manettes_action: None,
            manettes_occupe: None,
            manettes_message: None,
            manettes_mac: None,
            manettes_tx,
            manettes_rx,
            reseau_items: Vec::new(),
            reseau_instantane: None,
            reseau_lecture: false,
            reseau_occupe: None,
            reseau_message: None,
            reseau_invite: None,
            reseau_tx,
            reseau_rx,
            audio_items: Vec::new(),
            audio_instantane: None,
            audio_groupes: Vec::new(),
            audio_message: None,
            audio_appli_nom: None,
            attente: false,
            attente_chemin: None,
            derniere_appli: None,
            bus: String::new(),
            inst: String::new(),
            seq: 0,
            plugins: Vec::new(),
            fen_top: 0,
            fen_retour: Page::Accueil,
            fen_page_retour: Page::Accueil,
            icones: HashMap::new(),
            fenetres: Vec::new(),
            fen_items: Vec::new(),
            fen_menu: fenetre_items(session_console, false),
            stick_x_latched: false,
            stick_y_latched: false,
            touches_tenues: [false; 0x140],
            derniere_frappe: None,
            abs_x: (-32768, 32767),
            abs_y: (-32768, 32767),
            abs_rx: (-32768, 32767),
            abs_ry: (-32768, 32767),
            fps_idx: 0,
            fps_reel: None,
            mh_idx: 0,
            repr_idx: 1,
            vol: 50,
            vol_mute: false,
            son_jeu: None,
            son_app: None,
            bascule_app: None,
            bascule_jeu: None,
            bascule_launcher: None,
            bascule_sur_app: false,
            jeu_muet: false,
            evdev_node: None,
            hidraw_node: None,
            last_scan: Instant::now(),
            gate_sock: None,
            gate_nodes: 0,
            gate_on: false,
            slide_ms: 0,
            off: 0,
            pdep: None,
            kwin_retry_at: None,
            kwin_retry_plugin: None,
            inactivite: Duration::from_secs(10),
            compositor: None,
            layer_shell: None,
            clavier: None,
            kbd_surface: None,
            kbd_layer: None,
            kbd_buffers: Vec::new(),
            kbd_free: Vec::new(),
            kbd_ecran: (0, 0),
            kbd_size: (0, 0),
            kbd_configured: false,
            kbd_dirty: false,
            kbd_bouge: false,
            kbd_ouvert: false,
            kbd_saisie: false,
            kbd_saisie_titre: String::new(),
            derniere_activite: Instant::now(),
            derniere_nav: Instant::now() - Duration::from_secs(1),
            style_idx: 0,
            th: theme_retro(),
            police: None,
            glyphes: Vec::new(),
            rec_active: false,
            rec_fichier: String::new(),
            rec_pending: false,
        }
    }

    /* ---------- grab evdev ---------- */

    /// Identité de la manette qui pilote : famille (glyphes croix/rond) et
    /// transport (entrée « déconnecter »). Indépendant du grab : un node non
    /// lisible ne doit pas changer l'interface.
    fn detecter_manette(&mut self, path: &str) {
        self.pad_sony = std::env::var("PAD_SONY").map(|v| v == "1").unwrap_or(false)
            || pad_est_sony(path);
        self.pad_bt = std::env::var("PAD_BT_MAC")
            .ok()
            .or_else(|| pad_bt_mac(path));
        if let Some(mac) = &self.pad_bt {
            // la déconnexion BT vit dans le menu console (Home maintenu), pas
            // dans le panneau latéral
            println!("BT {mac}");
        }
        println!("PAD {} sony={} bt={}", path, self.pad_sony, self.pad_bt.is_some());
    }

    fn grab_pad(&mut self, path: &str) {
        let file = match OpenOptions::new().read(true).write(true).open(path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("grab: open {path}: {e}");
                return;
            }
        };
        let fd: OwnedFd = file.into();
        const EVIOCGRAB: libc::c_ulong = 0x4004_4590; // _IOW('E', 0x90, int)
        // Le mode souris vient de prêter la manette (Home) : son grab peut
        // encore être posé quelques millisecondes. On réessaie une seconde
        // avant d'abandonner — sans quoi le panneau s'ouvrait **aveugle**
        // (aucun événement reçu) et se refermait tout seul après 10 s.
        let mut grabe = false;
        for _ in 0..20 {
            if unsafe { libc::ioctl(fd.as_raw_fd(), EVIOCGRAB, 1) } == 0 {
                grabe = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !grabe {
            eprintln!("grab: EVIOCGRAB {path}: {}", std::io::Error::last_os_error());
            return;
        }
        unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };

        // plage réelle des axes : un pad peut être 0..255, un autre -32768..32767.
        // Un seuil fixe (±14000) ne marcherait que sur le second.
        #[repr(C)]
        struct AbsInfo {
            value: i32,
            minimum: i32,
            maximum: i32,
            fuzz: i32,
            flat: i32,
            resolution: i32,
        }
        const EVIOCGABS: libc::c_ulong = 0x8018_4540; // _IOR('E', 0x40+abs, input_absinfo)
        for code in 0u32..4 {
            let mut ai = AbsInfo {
                value: 0,
                minimum: 0,
                maximum: 0,
                fuzz: 0,
                flat: 0,
                resolution: 0,
            };
            let rc = unsafe {
                libc::ioctl(
                    fd.as_raw_fd(),
                    EVIOCGABS + code as libc::c_ulong,
                    &mut ai as *mut AbsInfo,
                )
            };
            if rc == 0 && ai.maximum > ai.minimum {
                let plage = (ai.minimum, ai.maximum);
                match code {
                    0 => self.abs_x = plage,
                    1 => self.abs_y = plage,
                    3 => self.abs_rx = plage,
                    _ => self.abs_ry = plage,
                }
            }
        }
        self.pad_path = Some(path.to_string());
        self.pad = Some(fd);
        // Bluetooth -> on proposera de déconnecter cette manette.
        // PAD_BT_MAC force la détection pour les tests à la manette virtuelle.
        self.evdev_node = Some(path.to_string());
        self.hidraw_node = pad_uniq(path).and_then(|u| hidraw_for_uniq(&u));
        if self.hidraw_node.is_some() {
            println!("HIDRAW {}", self.hidraw_node.clone().unwrap_or_default());
        }
        println!("GRABBED {path}");
        let _ = std::io::stdout().flush();
    }

    fn release_pad(&mut self) {
        if let Some(fd) = self.pad.take() {
            const EVIOCGRAB: libc::c_ulong = 0x4004_4590;
            unsafe { libc::ioctl(fd.as_raw_fd(), EVIOCGRAB, 0) };
            println!("RELEASED {}", self.pad_path.take().unwrap_or_default());
            let _ = std::io::stdout().flush();
        }
    }

    /// Home maintenu alors que le panneau est ouvert : `gpad-trigger` ne peut pas
    /// le voir (nous tenons le grab). On lui demande le menu système par
    /// SIGUSR1 et on se ferme ; il attend notre sortie (le pad doit être
    /// rendu, sinon `EVIOCGRAB` échoue côté menu système) puis lance l'overlay
    /// en mode console.
    fn surveiller_home(&mut self) {
        if self.console || self.attente || !self.home_down || self.home_console {
            return;
        }
        if self.home_at.elapsed() < Duration::from_millis(HOME_LONG_MS) {
            return;
        }
        self.home_console = true;
        self.dirty = true;
        println!("HOME MAINTENU -> menu systeme");
        if self.resident {
            // en résident, le processus ne meurt pas : c'est `cacher()` qui
            // prévient le déclencheur, une fois le grab rendu (sinon la
            // console se lance sur un node encore grabé).
            self.voir_console = true;
            self.request_close();
            return;
        }
        match self.declencheur {
            Some(p) if p > 1 => {
                self.status = "MENU SYSTEME".to_string();
                unsafe { libc::kill(p, libc::SIGUSR1) };
            }
            _ => {
                // sans gpad-trigger (banc), personne ne lancera le menu système :
                // on ferme quand même, un panneau figé serait pire
                self.status = "MENU SYSTEME: SANS TRIGGER".to_string();
                eprintln!("gpad-trigger absent (GPAD_TRIGGER_PID) : menu systeme impossible");
            }
        }
        self.request_close();
    }

    fn pump_pad(&mut self) {
        let Some(raw_fd) = self.pad.as_ref().map(|f| f.as_raw_fd()) else {
            return;
        };
        // fermeture demandée depuis la boucle : on rend la manette APRÈS
        // l'avoir fini de lire (fermer libère le fd qu'on lit — le numéro
        // serait réutilisé et la lecture suivante lirait un autre objet)
        let mut fermer_apres = false;
        loop {
            let mut ev: InputEvent = unsafe { std::mem::zeroed() };
            let n = unsafe {
                libc::read(
                    raw_fd,
                    &mut ev as *mut InputEvent as *mut libc::c_void,
                    std::mem::size_of::<InputEvent>(),
                )
            };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                let transitoire = matches!(e.kind(), std::io::ErrorKind::WouldBlock)
                    || e.raw_os_error() == Some(libc::EAGAIN);
                if !transitoire {
                    // node détruit : manette débranchée / BT coupé pendant l'overlay.
                    // On ne laisse pas un panneau orphelin sans manette.
                    println!("PAD_GONE {e}");
                    let _ = std::io::stdout().flush();
                    self.status = "MANETTE PARTIE".to_string();
                    self.pad = None;
                    self.pad_path = None;
                    self.request_close();
                }
                break;
            }
            if n < std::mem::size_of::<InputEvent>() as isize {
                break;
            }
            // Seule une **vraie** entrée repousse la fermeture automatique.
            // Pas « tout événement » : un stick qui dérive émet 124↔125 en
            // continu (mesuré sur un DualShock 4), et le panneau ne se fermait
            // plus jamais — 11 min de grab constatés, manette morte pour le jeu.
            if self.entree_significative(ev.type_, ev.code, ev.value) {
                self.derniere_activite = Instant::now();
            }
            // Home (BTN_MODE) : appui bref = fermer. Maintenu, il transforme
            // la direction suivante en combinaison — y compris panneau OUVERT,
            // puisque c'est nous qui tenons le grab (gpad-trigger nous est aveugle).
            if ev.type_ == EV_KEY && ev.code == BTN_MODE {
                // Même debounce que les autres boutons : un `value 1`
                // dupliqué n'est pas un second appui. Sans lui, il réarmait
                // le minuteur du maintien et pouvait annuler la fermeture
                // décidée par un combo (Home+direction).
                match frappe_nouvelle(
                    &mut self.touches_tenues,
                    &mut self.derniere_frappe,
                    ev.code,
                    ev.value,
                    Instant::now(),
                ) {
                    Frappe::Neuve => {}
                    rejet => {
                        println!("FRAPPE ignoree (Home {rejet:?})");
                        continue;
                    }
                }
                if ev.value == 1 {
                    self.home_down = true;
                    self.home_console = false;
                    self.home_at = Instant::now();
                } else if ev.value == 0 && self.home_down {
                    self.home_down = false;
                    if self.home_at.elapsed() < Duration::from_millis(600) {
                        if self.closing {
                            // Home pendant l'animation de fermeture (140 ms) :
                            // l'appui tombait dans le vide (`request_close`
                            // sort sur `closing`), donc il fallait appuyer
                            // DEUX fois pour revoir le panneau. On annule la
                            // fermeture et on rouvre (constaté le 25/11/2026).
                            self.closing = false;
                            self.anim = None;
                            self.fondu = None;
                            self.off = 0;
                            self.opacite = 1.0;
                            self.dirty = true;
                            println!("OPEN (Home, fermeture annulee)");
                        } else {
                            println!("CLOSE (Home)");
                            if self.kbd_ouvert {
                                fermer_apres = true;
                                break;
                            }
                            self.request_close();
                        }
                    }
                }
                continue;
            }

            // Clavier virtuel : la manette pilote les touches, plus le menu.
            // Home garde son rôle (appui court = fermer, maintenu = menu
            // système), il est traité juste au-dessus.
            if self.kbd_ouvert {
                let change = match (ev.type_, ev.code, ev.value) {
                    (EV_SYN, _, _) => false,
                    (EV_KEY, code, v) if v == 0 || v == 1 => {
                        let fermer = self
                            .clavier
                            .as_mut()
                            .is_some_and(|c| c.touche(code, v == 1));
                        if fermer {
                            fermer_apres = true;
                            break;
                        }
                        true
                    }
                    (EV_ABS, ABS_HAT0X, v) => {
                        self.clavier.as_mut().is_some_and(|c| c.hat(0, v))
                    }
                    (EV_ABS, ABS_HAT0Y, v) => {
                        self.clavier.as_mut().is_some_and(|c| c.hat(1, v))
                    }
                    (EV_ABS, ABS_X, v) => {
                        let n = norme_axe(v, self.abs_x);
                        self.clavier.as_mut().is_some_and(|c| c.stick_gauche(0, n))
                    }
                    (EV_ABS, ABS_Y, v) => {
                        let n = norme_axe(v, self.abs_y);
                        self.clavier.as_mut().is_some_and(|c| c.stick_gauche(1, n))
                    }
                    (EV_ABS, ABS_RX, v) => {
                        let n = norme_axe(v, self.abs_rx);
                        if let Some(c) = &mut self.clavier {
                            c.regler_droite(0, n);
                        }
                        false
                    }
                    (EV_ABS, ABS_RY, v) => {
                        let n = norme_axe(v, self.abs_ry);
                        if let Some(c) = &mut self.clavier {
                            c.regler_droite(1, n);
                        }
                        false
                    }
                    _ => false,
                };
                if change {
                    self.kbd_dirty = true;
                }
                continue;
            }

            // Une frappe = un appui **après** relâchement, et jamais deux
            // d'affilée en moins de `FRAPPE_MIN_MS`. Un second `value 1` sans
            // `value 0` entre les deux est un rapport dupliqué, pas une
            // pression ; deux impulsions à 20 ms sont un rebond de membrane.
            // Sans cette garde, un appui unique sur l'en-tête ouvrait la page
            // FENÊTRE **et** armait FERMER (confirmation déjà affichée).
            // Le relâchement est toujours retenu, même quand l'appui est jeté.
            if ev.type_ == EV_KEY {
                match frappe_nouvelle(
                    &mut self.touches_tenues,
                    &mut self.derniere_frappe,
                    ev.code,
                    ev.value,
                    Instant::now(),
                ) {
                    Frappe::Neuve => {}
                    rejet => {
                        println!("FRAPPE ignoree (code 0x{:x} {rejet:?})", ev.code);
                        continue;
                    }
                }
            }

            let act = match (ev.type_, ev.code, ev.value) {
                (EV_KEY, BTN_SOUTH, 1) => Some(Action::Accept),
                (EV_KEY, BTN_EAST, 1) => Some(Action::Cancel),
                // L1 et R1 font la même chose : changer de page
                (EV_KEY, BTN_TL, 1) => Some(Action::Page(-1)),
                (EV_KEY, BTN_TR, 1) => Some(Action::Page(1)),
                // gâchettes : changer de fenêtre active sans ouvrir le panneau
                (EV_KEY, BTN_TL2, 1) => Some(Action::Cycle(-1)),
                (EV_KEY, BTN_TR2, 1) => Some(Action::Cycle(1)),
                (EV_KEY, BTN_NORTH, 1) => Some(Action::Up),
                (EV_KEY, BTN_WEST, 1) => Some(Action::Down),
                (EV_ABS, ABS_HAT0X, v) if v != 0 => {
                    Some(if v < 0 { Action::Left } else { Action::Right })
                }
                (EV_ABS, ABS_HAT0Y, v) if v != 0 => {
                    Some(if v < 0 { Action::Up } else { Action::Down })
                }
                (EV_ABS, ABS_X, v) => {
                    let (mn, mx) = self.abs_x;
                    let demi = (mx - mn) / 2;
                    let centre = mn + demi;
                    // Hystérésis : armé en franchissant 1/3 de la demi-plage,
                    // réarmé seulement sous 1/6 (avec un seul seuil, un stick
                    // qui flotte autour ré-arme et repart → sauts de 2-3 lignes
                    // « parfois », constaté). Plus un délai minimal entre deux
                    // pas, pour le stick qui traverse d'un coup.
                    let ecart = (v - centre).abs();
                    if ecart <= demi / 6 {
                        self.stick_x_latched = false;
                    }
                    if ecart > demi / 3
                        && !self.stick_x_latched
                        && self.derniere_nav.elapsed() >= PAS_MIN
                    {
                        self.stick_x_latched = true;
                        self.derniere_nav = Instant::now();
                        Some(if v < centre { Action::Left } else { Action::Right })
                    } else {
                        None
                    }
                }
                (EV_ABS, ABS_Y, v) => {
                    let (mn, mx) = self.abs_y;
                    let demi = (mx - mn) / 2;
                    let centre = mn + demi;
                    // même hystérésis que X (1/3 pour armer, 1/6 pour réarmer)
                    // et même délai minimal : un stick ne fait pas deux pas
                    let ecart = (v - centre).abs();
                    if ecart <= demi / 6 {
                        self.stick_y_latched = false;
                    }
                    if ecart > demi / 3
                        && !self.stick_y_latched
                        && self.derniere_nav.elapsed() >= PAS_MIN
                    {
                        self.stick_y_latched = true;
                        self.derniere_nav = Instant::now();
                        Some(if v < centre { Action::Up } else { Action::Down })
                    } else {
                        None
                    }
                }
                (EV_SYN, _, _) => None,
                _ => None,
            };
            if let Some(a) = act {
                // Home + direction = combo : on ferme d'abord, on agit ensuite
                // (sinon le panneau se filme dans la capture/le clip). Mêmes
                // gestes que panneau fermé (gpad-trigger) : gauche =
                // enregistrement, haut = replay (démarrer, ou sauver s'il
                // tourne), bas = arrêter le buffer, droite = capture.
                if self.home_down
                    && matches!(a, Action::Left | Action::Right | Action::Up | Action::Down)
                {
                    self.home_down = false;
                    if !combo_jeton() {
                        println!("COMBO ignore (traite par le declencheur)");
                        continue;
                    }
                    let apres = match a {
                        Action::Left => Apres::Record,
                        Action::Right => Apres::Capture,
                        Action::Up if self.replay_active => Apres::Replay,
                        Action::Up => Apres::ReplayStart,
                        _ => Apres::ReplayStop,
                    };
                    self.combo_apres = Some(apres);
                    self.status = match apres {
                        Apres::Record => "COMBO: REC APRES FERMETURE",
                        Apres::Capture => "COMBO: CAPTURE APRES FERMETURE",
                        Apres::Replay => "COMBO: REPLAY APRES FERMETURE",
                        Apres::ReplayStart => "COMBO: REPLAY DEMARRAGE",
                        Apres::ReplayStop => "COMBO: REPLAY ARRET",
                        // jamais posés par un combo (menu console seulement)
                        Apres::Reboot => "COMBO: REBOOT",
                        Apres::Eteindre => "COMBO: EXTINCTION",
                        Apres::Veille => "COMBO: VEILLE",
                        Apres::DeconnecterSession => "COMBO: DECONNEXION",
                        Apres::ModeJeu => "COMBO: MODE JEU",
                        Apres::ModeBureau => "COMBO: MODE BUREAU",
                        Apres::ToutFermer => "COMBO: TOUT FERMER",
                    }
                    .to_string();
                    println!(
                        "COMBO {} -> fermeture puis action",
                        match a {
                            Action::Left => "Home+gauche",
                            Action::Up => "Home+haut",
                            Action::Down => "Home+bas",
                            _ => "Home+droite",
                        }
                    );
                    self.request_close();
                    continue;
                }
                self.apply(a);
            }
        }
        if fermer_apres {
            self.request_close();
        }
    }

    /// La liste affichée : accueil, catégorie, applications ou fenêtres.
    fn liste(&self) -> &Vec<Entree> {
        match self.page {
            Page::Accueil => &self.accueil,
            Page::Categorie(_) => &self.cat_items,
            Page::Applis => &self.applis,
            Page::Fenetre => &self.fen_menu,
            Page::Fenetres => &self.fen_items,
            Page::Manettes | Page::Manette => &self.manettes_items,
            Page::Reseau => &self.reseau_items,
            Page::Audio | Page::AudioAppli => &self.audio_items,
        }
    }

    /// Listes dépendantes de l'état, reconstruites d'un seul point :
    /// l'accueil, et la catégorie ouverte si l'on y est (`SAUVER REPLAY`
    /// n'existe que si le buffer tourne — une ligne grisée « INACTIF »
    /// n'apprend rien, demandé le 21/11/2026). Appelée à chaque changement de
    /// `replay_active` ; le curseur est ramené dans les bornes si la ligne
    /// qu'il visait a disparu.
    fn maj_accueil(&mut self) {
        // Le menu système (`--console`) n'est PAS l'accueil du panneau : sa
        // liste est celle des sorties. La reconstruire avec `accueil_items`
        // la remplaçait par les options du panneau dès qu'un état changeait
        // (replay qui tourne : la passe de `refresh_recorder` appelait ici,
        // même en console) — le menu Home affichait alors « Fermer / Volume
        // général / Options de capture… » à la place de « Mise en veille /
        // Mode bureau / Éteindre… », vécu le 26/11/2026 en session jeu
        // (invisible au bureau : sans buffer de replay, rien n'appelle ici).
        self.accueil = liste_accueil(
            self.console,
            self.session_console,
            self.pad_bt.is_some(),
            self.scan_actif,
            self.scan_succes.is_some(),
            self.dispo(),
        );
        if let Page::Categorie(cat) = self.page {
            self.cat_items = cat.entrees(self.dispo());
        }
        let n = self.liste().len();
        if self.selected >= n {
            self.selected = n.saturating_sub(1);
        }
    }

    /// Libellé principal de l'état du scan (ligne dynamique du menu).
    fn scan_libelle(&self) -> String {
        if let Some(e) = &self.scan_etat {
            btscan::libelle_etat(e)
        } else if self.scan_actif {
            "RECHERCHE DE MANETTE...".to_string()
        } else {
            "SCAN ARRETE".to_string()
        }
    }

    /// Compte des manettes trouvées pendant le scan.
    fn scan_trouves(&self) -> String {
        btscan::libelle_trouves(self.scan_etat.as_ref())
    }

    /// Lance le scan manuel : helper `gpad --bt-scan --manual` sans timeout,
    /// état partagé dans le fichier de scan. Le menu se bloque jusqu'à
    /// l'arrêt manuel ou la connexion d'une manette.
    fn demarrer_scan_manuel(&mut self) {
        if self.scan_actif {
            return;
        }
        let chemin = btscan::chemin_etat();
        if let Some(etat) = btscan::EtatScan::lire_depuis(&chemin) {
            if etat.pid > 1
                && etat.pid != std::process::id()
                && etat.mode != "manual"
                && btscan::process_vivant(etat.pid)
            {
                println!("BT SCAN: scan auto {} arrete (priorite manuelle)", etat.pid);
                btscan::arreter(etat.pid);
                btscan::attendre_mort(etat.pid, Duration::from_millis(800));
            }
        }
        let exe = std::env::current_exe().unwrap_or_else(|_| "/usr/bin/gpad".into());
        let mut cmd = std::process::Command::new(&exe);
        cmd.args([
            "--bt-scan",
            "--manual",
            "--state",
            &chemin.to_string_lossy(),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        match cmd.spawn() {
            Ok(enfant) => {
                let pid = enfant.id();
                drop(enfant);
                self.scan_pid = Some(pid);
                self.scan_actif = true;
                self.scan_succes = None;
                self.scan_etat = Some(btscan::EtatScan {
                    pid,
                    mode: "manual".to_string(),
                    phase: btscan::Phase::Scan,
                    ..Default::default()
                });
                self.scan_demarre = Instant::now();
                self.scan_vu_at = Instant::now();
                self.maj_accueil();
                if let Some(i) = self
                    .liste()
                    .iter()
                    .position(|e| *e == Entree::Action("ARRETER LE SCAN"))
                {
                    self.selected = i;
                }
                self.status = "SCAN MANUEL".to_string();
                self.dirty = true;
                println!("BT SCAN MANUEL pid={pid} etat={}", chemin.display());
            }
            Err(e) => {
                self.status = format!("SCAN IMPOSSIBLE: {e}");
                println!("BT SCAN IMPOSSIBLE: {e}");
            }
        }
    }

    /// Arrête le scan manuel (action visible du menu) et rend la sortie.
    fn arreter_scan_manuel(&mut self) {
        let pid = self
            .scan_etat
            .as_ref()
            .map(|e| e.pid)
            .filter(|p| *p > 1)
            .or(self.scan_pid);
        if let Some(p) = pid {
            btscan::arreter(p);
            btscan::attendre_mort(p, Duration::from_millis(700));
        }
        if let Some(p) = self.scan_pid.take() {
            let mut st = 0;
            unsafe {
                libc::waitpid(p as i32, &mut st, libc::WNOHANG);
            }
        }
        let _ = std::fs::remove_file(btscan::chemin_etat());
        self.scan_actif = false;
        self.scan_succes = None;
        self.scan_etat = None;
        self.maj_accueil();
        if let Some(i) = self
            .liste()
            .iter()
            .position(|e| *e == Entree::Action("RECHERCHER UNE MANETTE"))
        {
            self.selected = i;
        }
        self.status = "SCAN ARRETE".to_string();
        self.dirty = true;
        println!("BT STOP MANUEL");
    }

    /// Succès du scan manuel : coupe le helper, affiche la manette connectée
    /// et libère le menu (fermeture automatique peu après).
    fn scan_reussite(&mut self, etat: btscan::EtatScan) {
        let pid = if etat.pid > 1 {
            Some(etat.pid)
        } else {
            self.scan_pid
        };
        if let Some(p) = pid {
            btscan::arreter(p);
            btscan::attendre_mort(p, Duration::from_millis(600));
        }
        if let Some(p) = self.scan_pid.take() {
            let mut st = 0;
            unsafe {
                libc::waitpid(p as i32, &mut st, libc::WNOHANG);
            }
        }
        let _ = std::fs::remove_file(btscan::chemin_etat());
        let nom = if etat.nom.is_empty() {
            etat.mac.clone()
        } else {
            etat.nom.clone()
        };
        self.scan_actif = false;
        self.scan_etat = Some(etat);
        self.scan_succes = Some(Instant::now());
        self.maj_accueil();
        self.selected = 0;
        self.status = format!("MANETTE CONNECTEE : {nom}");
        self.dirty = true;
        println!("BT CONNECTE {nom} -> menu libere");
    }

    /// Échec inattendu du helper manuel (bluetoothctl absent, processus tué) :
    /// on ne laisse pas le menu bloqué à vie.
    fn scan_interrompu(&mut self, raison: &str) {
        let pid = self
            .scan_etat
            .as_ref()
            .map(|e| e.pid)
            .filter(|p| *p > 1)
            .or(self.scan_pid);
        if let Some(p) = pid {
            btscan::arreter(p);
            btscan::attendre_mort(p, Duration::from_millis(400));
        }
        self.scan_pid = None;
        let _ = std::fs::remove_file(btscan::chemin_etat());
        self.scan_actif = false;
        self.scan_succes = None;
        self.scan_etat = None;
        self.maj_accueil();
        self.status = format!("SCAN INTERROMPU: {raison}");
        self.dirty = true;
        println!("BT SCAN INTERROMPU: {raison}");
    }

    /// Relit le fichier d'état du scan manuel et met à jour menu/verrou.
    fn rafraichir_scan(&mut self) {
        if self.scan_actif || self.scan_succes.is_some() {
            if self.scan_succes.is_some() {
                if self.scan_succes.is_some_and(|t| t.elapsed() >= Duration::from_millis(1200))
                    && self.visible
                    && !self.closing
                {
                    self.scan_succes = None;
                    self.request_close();
                }
                return;
            }
            if self.scan_vu_at.elapsed() < Duration::from_millis(100) {
                return;
            }
            self.scan_vu_at = Instant::now();
            let chemin = btscan::chemin_etat();
            let etat = btscan::EtatScan::lire_depuis(&chemin);
            if let Some(e) = &etat {
                if e.phase == btscan::Phase::Connecte {
                    let e = e.clone();
                    self.scan_reussite(e);
                    return;
                }
                if self.scan_etat.as_ref() != Some(e) {
                    println!(
                        "BT ETAT phase={} nom={} trouves={}",
                        e.phase.cle(),
                        e.nom,
                        e.trouves
                    );
                    self.scan_etat = Some(e.clone());
                    self.dirty = true;
                }
                if e.pid > 1 && !btscan::process_vivant(e.pid) {
                    let raison = if e.phase == btscan::Phase::Erreur {
                        if e.message.is_empty() {
                            "erreur Bluetooth".to_string()
                        } else {
                            e.message.clone()
                        }
                    } else {
                        "helper de scan arrete".to_string()
                    };
                    self.scan_interrompu(&raison);
                }
                return;
            }
            // Pas encore de fichier : le helper vient de démarrer, ou il est
            // mort avant d'écrire (verrou tenu, bluetoothctl absent).
            let pid = self.scan_pid;
            let fini = pid.is_some_and(|p| !btscan::process_vivant(p));
            if fini && self.scan_demarre.elapsed() > Duration::from_millis(500) {
                self.scan_interrompu("helper de scan arrete");
            } else if self.scan_demarre.elapsed() > Duration::from_secs(4) {
                self.scan_interrompu("scan Bluetooth sans reponse");
            }
        }
    }

    /* ---------- page MANETTES : appairage Bluetooth manuel ---------- */

    fn manette_courante(&self) -> Option<&gablue_pads::Appareil> {
        let mac = self.manettes_mac.as_ref()?;
        self.manettes_appareils.iter().find(|a| &a.mac == mac)
    }

    /// Reconstruit les lignes de la page MANETTES ou MANETTE à partir de
    /// l'inventaire et de l'état courant ; la sélection suit la même entrée
    /// quand elle existe encore (l'insertion d'un message ne la déplace pas).
    fn maj_manettes_items(&mut self) {
        let mut items = Vec::new();
        match self.page {
            Page::Manette => {
                items.push(Entree::ManetteTitre);
                if self.manettes_message.is_some() {
                    items.push(Entree::ManettesMessage);
                }
                // déjà appairée : pas de ligne « Connecter » (l'allumer au
                // bouton PS la reconnecte seule) ; reste l'oubli de l'appairage
                if self.manette_courante().is_some_and(|a| {
                    !matches!(
                        gablue_pads::action_pour(a),
                        gablue_pads::Action::Aucune
                    )
                }) {
                    items.push(Entree::ManettePrimaire);
                }
                if self
                    .manette_courante()
                    .is_some_and(|a| a.apparie || a.connecte)
                {
                    items.push(Entree::ManetteOublier);
                }
            }
            Page::Manettes => {
                items.push(Entree::ScanManettes);
                if self.manettes_scan_en_cours {
                    items.push(Entree::ManettesRecherche);
                }
                if self.manettes_message.is_some() {
                    items.push(Entree::ManettesMessage);
                }
                if self.manettes_appareils.is_empty() && !self.manettes_scan_en_cours {
                    items.push(Entree::ManettesVide);
                }
                // sections par état (l'inventaire est déjà trié connectées,
                // appairées, puis nom) : même lecture que le réseau
                let mut groupe = 0u8;
                for (i, appareil) in self.manettes_appareils.iter().enumerate() {
                    let g = if appareil.connecte {
                        1
                    } else if appareil.apparie {
                        2
                    } else {
                        3
                    };
                    if g != groupe {
                        items.push(Entree::Titre(match g {
                            1 => "MANETTES CONNECTEES",
                            2 => "MANETTES APPAIREES",
                            _ => "AUTRES MANETTES",
                        }));
                        groupe = g;
                    }
                    items.push(Entree::Manette(i));
                }
            }
            _ => {}
        }
        let ancien = self.manettes_items.get(self.selected).copied();
        self.manettes_items = items;
        if let Some(e) = ancien {
            if let Some(pos) = self.manettes_items.iter().position(|x| *x == e) {
                self.selected = pos;
            }
        }
        let n = self.manettes_items.len();
        if self.selected >= n {
            self.selected = n.saturating_sub(1);
        }
        if n > 0 && !self.manettes_items[self.selected].selectionnable() {
            if let Some(i) = self.manettes_items.iter().position(|e| e.selectionnable()) {
                self.selected = i;
            }
        }
    }

    fn lancer_inventaire_manettes(&mut self) {
        if let Some(prev) = self.manettes_inventaire.take() {
            prev.arreter();
        }
        let tx = self.manettes_tx.clone();
        self.manettes_inventaire = Some(gablue_pads::inventaire_async(move |ev| {
            let _ = tx.send(ev);
        }));
    }

    /// Ouvre la page MANETTES (accueil, menu système ou banc `--focus manettes`).
    fn entrer_manettes(&mut self) {
        self.arreter_manettes();
        self.page = Page::Manettes;
        self.pdep = None;
        self.reg_top = 0;
        self.selected = 0;
        self.arme = None;
        self.manettes_mac = None;
        self.manettes_appareils.clear();
        self.manettes_message = Some(("LECTURE DES MANETTES...".to_string(), false));
        self.maj_manettes_items();
        self.selected = self.premier_action();
        self.status = "MANETTES".to_string();
        self.lancer_inventaire_manettes();
        self.dirty = true;
        println!("PAGE MANETTES");
    }

    /// Ouvre les actions d'une manette (Synchroniser/Connecter/Déconnecter,
    /// Oublier l'appairage) — la manette reste la cible unique de la page.
    fn entrer_manette(&mut self, idx: usize) {
        let Some(appareil) = self.manettes_appareils.get(idx) else {
            return;
        };
        let mac = appareil.mac.clone();
        let nom = appareil.nom.clone();
        self.manettes_mac = Some(mac.clone());
        self.page = Page::Manette;
        self.pdep = None;
        self.reg_top = 0;
        self.arme = None;
        self.manettes_message = None;
        self.maj_manettes_items();
        self.selected = self.premier_action();
        self.status = "MANETTE".to_string();
        self.dirty = true;
        println!("PAGE MANETTE {mac} ({nom})");
    }

    /// Retour de la page MANETTE à la liste, curseur sur la manette quittée.
    fn retour_manettes(&mut self) {
        let mac = self.manettes_mac.take();
        self.page = Page::Manettes;
        self.pdep = None;
        self.reg_top = 0;
        self.arme = None;
        self.maj_manettes_items();
        if let Some(mac) = mac {
            if let Some(idx) = self.manettes_appareils.iter().position(|a| a.mac == mac) {
                if let Some(pos) = self
                    .manettes_items
                    .iter()
                    .position(|e| *e == Entree::Manette(idx))
                {
                    self.selected = pos;
                }
            }
        }
        if self
            .manettes_items
            .get(self.selected)
            .is_some_and(|e| !e.selectionnable())
        {
            self.selected = self.premier_action();
        }
        self.status = "MANETTES".to_string();
        self.dirty = true;
        println!("MANETTE retour");
    }

    /// Arrête scan, inventaire et action en cours : appelé à la sortie de la
    /// page, à la fermeture du menu et en fin de session (aucun `bluetoothctl`
    /// ne doit survivre à l'écran qui l'a lancé).
    fn arreter_manettes(&mut self) {
        if let Some(pid) = self.manettes_scan_pid.take() {
            btscan::arreter(pid);
            btscan::attendre_mort(pid, Duration::from_millis(800));
            let _ = std::fs::remove_file(btscan::chemin_etat());
        }
        if let Some(travail) = self.manettes_inventaire.take() {
            travail.arreter();
        }
        if let Some(travail) = self.manettes_action.take() {
            travail.arreter();
        }
        self.manettes_scan_en_cours = false;
        self.manettes_scan_etat = None;
        self.manettes_occupe = None;
    }

    fn quitter_manettes_si_besoin(&mut self, ancienne: Page, nouvelle: Page) {
        let dans = |p: Page| matches!(p, Page::Manettes | Page::Manette);
        if dans(ancienne) && !dans(nouvelle) {
            self.arreter_manettes();
            self.manettes_mac = None;
        }
    }

    /// Lance la recherche + association continue : helper `gpad --bt-scan
    /// --manual` (scan sans timeout, appairage/confiance/connexion de chaque
    /// manette trouvée, sans s'arrêter à la première) jusqu'à l'arrêt manuel
    /// ou la fermeture de la page. Coupe un éventuel scan auto/manuel avant.
    fn demarrer_scan_manettes(&mut self) {
        if self.manettes_scan_en_cours {
            return;
        }
        self.rafraichir_manettes();
        if let Err(e) = gablue_pads::verifier_outil() {
            self.manettes_message = Some((maj_ascii(&format!("bluetooth : {e}")), true));
            self.maj_manettes_items();
            self.dirty = true;
            println!("BT MANETTES scan impossible: {e}");
            return;
        }
        let chemin = btscan::chemin_etat();
        if let Some(etat) = btscan::EtatScan::lire_depuis(&chemin) {
            if etat.pid > 1
                && etat.pid != std::process::id()
                && btscan::process_vivant(etat.pid)
            {
                println!(
                    "BT MANETTES: scan helper {} arrete (priorite manuelle)",
                    etat.pid
                );
                btscan::arreter(etat.pid);
                btscan::attendre_mort(etat.pid, Duration::from_millis(800));
            }
        }
        let _ = std::fs::remove_file(&chemin);
        if let Some(prev) = self.manettes_inventaire.take() {
            prev.arreter();
        }
        let exe = std::env::current_exe().unwrap_or_else(|_| "/usr/bin/gpad".into());
        let mut cmd = std::process::Command::new(&exe);
        cmd.args([
            "--bt-scan",
            "--manual",
            "--state",
            &chemin.to_string_lossy(),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        match cmd.spawn() {
            Ok(enfant) => {
                let pid = enfant.id();
                drop(enfant);
                self.manettes_scan_pid = Some(pid);
                self.manettes_scan_etat = Some(btscan::EtatScan {
                    pid,
                    mode: "manual".to_string(),
                    phase: btscan::Phase::Scan,
                    ..Default::default()
                });
                self.manettes_scan_demarre = Instant::now();
                self.manettes_scan_vu = Instant::now();
                self.manettes_scan_en_cours = true;
                self.manettes_occupe = None;
                self.manettes_message = None;
                self.maj_manettes_items();
                self.status = "RECHERCHE MANETTES".to_string();
                self.dirty = true;
                println!("BT MANETTES scan auto-pairing pid={pid} etat={}", chemin.display());
            }
            Err(e) => {
                self.manettes_message = Some((maj_ascii(&format!("bluetooth : {e}")), true));
                self.maj_manettes_items();
                self.dirty = true;
                println!("BT MANETTES scan impossible: {e}");
            }
        }
    }

    /// Arrête la recherche et l'association à la demande sans quitter la page ;
    /// le helper et son `bluetoothctl` reçoivent SIGTERM.
    fn arreter_scan_manettes(&mut self, message: bool) {
        let etait_actif = self.manettes_scan_en_cours || self.manettes_scan_pid.is_some();
        if let Some(pid) = self.manettes_scan_pid.take() {
            btscan::arreter(pid);
            btscan::attendre_mort(pid, Duration::from_millis(800));
            let _ = std::fs::remove_file(btscan::chemin_etat());
        }
        self.manettes_scan_en_cours = false;
        self.manettes_scan_etat = None;
        self.manettes_occupe = None;
        if message && etait_actif {
            self.manettes_message = Some(("RECHERCHE ARRETEE".to_string(), false));
        }
        self.maj_manettes_items();
        self.status = "SCAN ARRETE".to_string();
        self.dirty = true;
        if etait_actif {
            println!("BT MANETTES stop scan");
        }
    }

    /// Lance l'action principale (Synchroniser / Connecter / Déconnecter) de la
    /// manette ouverte dans la page MANETTE.
    fn lancer_action_manette(&mut self) {
        let Some(appareil) = self.manette_courante().cloned() else {
            return;
        };
        if self.manettes_occupe.is_some() || self.manettes_action.is_some() {
            self.manettes_message = Some(("ACTION DEJA EN COURS".to_string(), true));
            self.maj_manettes_items();
            self.dirty = true;
            return;
        }
        if self.manettes_scan_en_cours || self.manettes_scan_pid.is_some() {
            self.arreter_scan_manettes(false);
        }
        if let Some(prev) = self.manettes_inventaire.take() {
            prev.arreter();
        }
        let action = gablue_pads::action_pour(&appareil);
        let initial = match action {
            gablue_pads::Action::Synchroniser => "APPAIRAGE...",
            gablue_pads::Action::Connecter => "CONNEXION...",
            gablue_pads::Action::Deconnecter => "DECONNEXION...",
            gablue_pads::Action::Aucune => {
                self.manettes_message = Some(("AUCUNE ACTION".to_string(), true));
                self.maj_manettes_items();
                self.dirty = true;
                return;
            }
        };
        let mac = appareil.mac.clone();
        let nom = appareil.nom.clone();
        let tx = self.manettes_tx.clone();
        let emit = move |ev| {
            let _ = tx.send(ev);
        };
        let travail = match action {
            gablue_pads::Action::Synchroniser => gablue_pads::appairer_async(mac.clone(), emit),
            gablue_pads::Action::Connecter => gablue_pads::connecter_async(mac.clone(), emit),
            gablue_pads::Action::Deconnecter => gablue_pads::deconnecter_async(mac.clone(), emit),
            gablue_pads::Action::Aucune => unreachable!(),
        };
        self.manettes_action = Some(travail);
        self.manettes_occupe = Some((mac.clone(), initial.to_string()));
        self.manettes_message = Some((initial.to_string(), false));
        self.maj_manettes_items();
        self.dirty = true;
        println!(
            "BT MANETTES ACTION mac={mac} nom={nom} action={}",
            gablue_pads::libelle_action(action)
        );
    }

    /// Oublie l'appairage de la manette ouverte (suppression de l'entrée BlueZ).
    fn lancer_oublier_manette(&mut self) {
        let Some(appareil) = self.manette_courante().cloned() else {
            return;
        };
        if self.manettes_occupe.is_some() || self.manettes_action.is_some() {
            self.manettes_message = Some(("ACTION DEJA EN COURS".to_string(), true));
            self.maj_manettes_items();
            self.dirty = true;
            return;
        }
        if self.manettes_scan_en_cours || self.manettes_scan_pid.is_some() {
            self.arreter_scan_manettes(false);
        }
        if let Some(prev) = self.manettes_inventaire.take() {
            prev.arreter();
        }
        let mac = appareil.mac.clone();
        let nom = appareil.nom.clone();
        let tx = self.manettes_tx.clone();
        let travail = gablue_pads::oublier_async(mac.clone(), move |ev| {
            let _ = tx.send(ev);
        });
        self.manettes_action = Some(travail);
        self.manettes_occupe = Some((mac.clone(), "OUBLI...".to_string()));
        self.manettes_message = Some(("OUBLI DE L'APPAIRAGE...".to_string(), false));
        self.maj_manettes_items();
        self.dirty = true;
        println!("BT MANETTES OUBLI mac={mac} nom={nom}");
    }

    /// Traite les évènements des fils Bluetooth (scan, inventaire, actions).
    fn rafraichir_manettes(&mut self) {
        self.rafraichir_scan_manettes();
        while let Ok(ev) = self.manettes_rx.try_recv() {
            self.traiter_evenement_manettes(ev);
        }
    }

    /// Suit le fichier d'état du helper `--bt-scan --manual` lancé par la page
    /// MANETTES : affiche l'étape (trouvée, appairage, connexion, connectée)
    /// et relit l'inventaire pour montrer les manettes associées au fil de
    /// l'eau. Le helper ne s'arrête pas après la première : la recherche
    /// continue jusqu'au bouton Arrêter ou à la sortie de la page.
    fn rafraichir_scan_manettes(&mut self) {
        if !self.manettes_scan_en_cours {
            return;
        }
        let Some(pid) = self.manettes_scan_pid else { return; };
        if self.manettes_scan_vu.elapsed() < Duration::from_millis(120) {
            return;
        }
        self.manettes_scan_vu = Instant::now();
        let chemin = btscan::chemin_etat();
        let etat = btscan::EtatScan::lire_depuis(&chemin);
        if let Some(e) = etat {
            if e.pid != 0 && e.pid != pid {
                return;
            }
            let change = self.manettes_scan_etat.as_ref() != Some(&e);
            if change {
                println!(
                    "BT MANETTES scan phase={} nom={} trouves={}",
                    e.phase.cle(),
                    e.nom,
                    e.trouves
                );
                self.manettes_scan_etat = Some(e.clone());
                let (occupe, message) = match e.phase {
                    btscan::Phase::Scan | btscan::Phase::Pause => (None, None),
                    btscan::Phase::Trouve => {
                        let nom = if e.nom.is_empty() { e.mac.clone() } else { e.nom.clone() };
                        (
                            Some((e.mac.clone(), "TROUVEE".to_string())),
                            Some((maj_ascii(&format!("trouvee : {nom}")), false)),
                        )
                    }
                    btscan::Phase::Appairage => (
                        Some((e.mac.clone(), "APPAIRAGE...".to_string())),
                        Some((maj_ascii(&format!(
                            "appairage : {}",
                            if e.nom.is_empty() { &e.mac } else { &e.nom }
                        )), false)),
                    ),
                    btscan::Phase::Connexion => (
                        Some((e.mac.clone(), "CONNEXION...".to_string())),
                        Some((maj_ascii(&format!(
                            "connexion : {}",
                            if e.nom.is_empty() { &e.mac } else { &e.nom }
                        )), false)),
                    ),
                    btscan::Phase::Connecte => (
                        Some((e.mac.clone(), "CONNECTEE".to_string())),
                        Some((maj_ascii(&btscan::libelle_etat(&e)), false)),
                    ),
                    btscan::Phase::Erreur => (
                        None,
                        Some((maj_ascii(&btscan::libelle_etat(&e)), true)),
                    ),
                    btscan::Phase::Arrete => (None, None),
                };
                self.manettes_occupe = occupe;
                self.manettes_message = message;
                if matches!(
                    e.phase,
                    btscan::Phase::Trouve | btscan::Phase::Connecte
                ) {
                    self.lancer_inventaire_manettes();
                }
                self.maj_manettes_items();
                self.dirty = true;
            }
            if e.pid > 1 && !btscan::process_vivant(e.pid) {
                let raison = if e.phase == btscan::Phase::Erreur && !e.message.is_empty() {
                    e.message.clone()
                } else {
                    "recherche bluetooth arretee".to_string()
                };
                self.manettes_scan_pid = None;
                self.manettes_scan_en_cours = false;
                self.manettes_scan_etat = None;
                self.manettes_occupe = None;
                self.manettes_message = Some((maj_ascii(&format!("recherche : {raison}")), true));
                self.maj_manettes_items();
                self.dirty = true;
                println!("BT MANETTES scan fini: {raison}");
                self.lancer_inventaire_manettes();
            }
            return;
        }
        if !btscan::process_vivant(pid) && self.manettes_scan_demarre.elapsed() > Duration::from_millis(500)
        {
            self.manettes_scan_pid = None;
            self.manettes_scan_en_cours = false;
            self.manettes_scan_etat = None;
            self.manettes_occupe = None;
            self.manettes_message = Some(("RECHERCHE IMPOSSIBLE".to_string(), true));
            self.maj_manettes_items();
            self.dirty = true;
            println!("BT MANETTES scan fini sans etat");
            self.lancer_inventaire_manettes();
        }
    }

    fn traiter_evenement_manettes(&mut self, ev: gablue_pads::Evenement) {
        let sur_page = matches!(self.page, Page::Manettes | Page::Manette);
        match ev {
            gablue_pads::Evenement::ScanProgres { mac, nom } => {
                if !sur_page {
                    return;
                }
                println!("BT MANETTES trouve {mac} ({nom})");
                if let Some(appareil) = self
                    .manettes_appareils
                    .iter_mut()
                    .find(|a| a.mac.eq_ignore_ascii_case(&mac))
                {
                    if appareil.nom.eq_ignore_ascii_case(&mac) || appareil.nom.is_empty() {
                        appareil.nom = nom.clone();
                    }
                } else {
                    self.manettes_appareils.push(gablue_pads::Appareil {
                        mac,
                        nom: nom.clone(),
                        famille: gablue_pads::famille(None, &nom),
                        apparie: false,
                        connecte: false,
                        trusted: false,
                        batterie: None,
                    });
                }
                trier_appareils(&mut self.manettes_appareils);
                self.maj_manettes_items();
                self.dirty = true;
            }
            gablue_pads::Evenement::ScanTermine(resultat) => {
                self.manettes_scan_en_cours = false;
                if !sur_page {
                    return;
                }
                match resultat {
                    Ok(liste) => {
                        let n = liste.len();
                        self.manettes_appareils = liste;
                        self.manettes_message = if n == 0 {
                            Some(("AUCUNE MANETTE TROUVEE".to_string(), false))
                        } else {
                            None
                        };
                        println!(
                            "BT MANETTES scan termine n={n} [{}]",
                            resume_appareils(&self.manettes_appareils)
                        );
                    }
                    Err(e) if gablue_pads::est_annule(&e) => {}
                    Err(e) => {
                        self.manettes_message =
                            Some((maj_ascii(&format!("recherche : {e}")), true));
                        println!("BT MANETTES scan erreur: {e}");
                    }
                }
                self.maj_manettes_items();
                self.dirty = true;
            }
            gablue_pads::Evenement::Inventaire(resultat) => {
                self.manettes_inventaire = None;
                if !sur_page {
                    return;
                }
                let mut retour_liste = false;
                match resultat {
                    Ok(liste) => {
                        let n = liste.len();
                        self.manettes_appareils = liste;
                        trier_appareils(&mut self.manettes_appareils);
                        if self
                            .manettes_message
                            .as_ref()
                            .is_some_and(|(m, _)| m == "LECTURE DES MANETTES...")
                        {
                            self.manettes_message = None;
                        }
                        if self.page == Page::Manette {
                            let existe = self.manettes_mac.as_ref().is_some_and(|mac| {
                                self.manettes_appareils.iter().any(|a| &a.mac == mac)
                            });
                            if !existe {
                                self.page = Page::Manettes;
                                self.manettes_mac = None;
                                self.reg_top = 0;
                                self.arme = None;
                                self.status = "MANETTES".to_string();
                                retour_liste = true;
                                println!("MANETTE disparue -> MANETTES");
                            }
                        }
                        println!(
                            "BT MANETTES INVENTAIRE n={n} [{}]",
                            resume_appareils(&self.manettes_appareils)
                        );
                    }
                    Err(e) if gablue_pads::est_annule(&e) => {}
                    Err(e) => {
                        self.manettes_message =
                            Some((maj_ascii(&format!("bluetooth : {e}")), true));
                        println!("BT MANETTES inventaire erreur: {e}");
                    }
                }
                self.maj_manettes_items();
                if retour_liste {
                    self.selected = self.premier_action();
                }
                self.dirty = true;
            }
            gablue_pads::Evenement::ActionEtape { mac, libelle } => {
                if !sur_page {
                    return;
                }
                // n'accepte que l'étape de l'action courante (un évènement en
                // retard d'une action annulée ne doit pas écraser l'affichage)
                if self
                    .manettes_occupe
                    .as_ref()
                    .is_none_or(|(m, _)| m != &mac)
                {
                    return;
                }
                let etape = maj_ascii(&libelle);
                self.manettes_occupe = Some((mac, etape.clone()));
                self.manettes_message = Some((etape.clone(), false));
                println!("BT MANETTES etape {etape}");
                self.maj_manettes_items();
                self.dirty = true;
            }
            gablue_pads::Evenement::ActionTerminee { mac, resultat } => {
                if !sur_page
                    || self
                        .manettes_occupe
                        .as_ref()
                        .is_none_or(|(m, _)| m != &mac)
                {
                    return;
                }
                self.manettes_action = None;
                self.manettes_occupe = None;
                match resultat {
                    Ok(ok) => {
                        let msg = maj_ascii(&ok);
                        println!("BT MANETTES FIN mac={mac} ok={ok}");
                        self.manettes_message = Some((msg, false));
                    }
                    Err(e) if gablue_pads::est_annule(&e) => {
                        println!("BT MANETTES FIN mac={mac} annule");
                    }
                    Err(e) => {
                        println!("BT MANETTES FIN mac={mac} erreur={e}");
                        self.manettes_message = Some((maj_ascii(&e), true));
                    }
                }
                self.maj_manettes_items();
                self.dirty = true;
                self.lancer_inventaire_manettes();
            }
        }
    }

    /* ---------- page RESEAU : filaire / Wi-Fi via nmcli ---------- */

    /// Reconstruit les lignes de la page RESEAU ; la sélection suit la même
    /// entrée quand elle existe encore (l'insertion d'un message ne la déplace
    /// pas).
    fn maj_reseau_items(&mut self) {
        let mut items = vec![Entree::ScanReseau];
        if self.reseau_message.is_some() {
            items.push(Entree::ReseauMessage);
        }
        if let Some(instantane) = &self.reseau_instantane {
            // sections explicites : le filaire et le Wi-Fi ne partagent plus
            // une liste plate où ils se confondaient (constaté le 30/12/2026)
            if !instantane.filaires.is_empty() {
                items.push(Entree::Titre("RESEAU FILAIRE"));
                for i in 0..instantane.filaires.len() {
                    items.push(Entree::Filaire(i));
                }
            }
            if instantane.wifi.is_some() {
                items.push(Entree::Titre("RESEAUX WI-FI"));
                for i in 0..instantane.reseaux.len() {
                    items.push(Entree::Wifi(i));
                }
                if instantane.reseaux.is_empty() {
                    items.push(Entree::ReseauVide);
                }
            } else if instantane.filaires.is_empty() {
                items.push(Entree::ReseauVide);
            }
        }
        let ancien = self.reseau_items.get(self.selected).copied();
        self.reseau_items = items;
        if let Some(e) = ancien {
            if let Some(pos) = self.reseau_items.iter().position(|x| *x == e) {
                self.selected = pos;
            }
        }
        let n = self.reseau_items.len();
        if self.selected >= n {
            self.selected = n.saturating_sub(1);
        }
        if n > 0 && !self.reseau_items[self.selected].selectionnable() {
            if let Some(i) = self.reseau_items.iter().position(|e| e.selectionnable()) {
                self.selected = i;
            }
        }
    }

    /// Ouvre la page RESEAU (accueil, menu système ou banc `--focus reseau`).
    fn entrer_reseau(&mut self) {
        self.arreter_reseau();
        self.page = Page::Reseau;
        self.pdep = None;
        self.reg_top = 0;
        self.selected = 0;
        self.arme = None;
        self.reseau_instantane = None;
        self.reseau_message =
            Some(("lecture du réseau et scan Wi-Fi...".to_string(), false));
        self.reseau_lecture = true;
        self.maj_reseau_items();
        self.selected = self.premier_action();
        self.status = "OPTIONS RESEAU".to_string();
        self.lancer_instantane_reseau(true);
        self.dirty = true;
        println!("PAGE RESEAU");
    }

    /// Sortie de la page : plus de lecture/action ni de mot de passe en
    /// attente (les fils nmcli sont courts et ignorés hors page).
    fn arreter_reseau(&mut self) {
        self.reseau_lecture = false;
        self.reseau_occupe = None;
        self.reseau_invite = None;
    }

    fn quitter_reseau_si_besoin(&mut self, ancienne: Page, nouvelle: Page) {
        if ancienne == Page::Reseau && nouvelle != Page::Reseau {
            self.arreter_reseau();
            self.reseau_message = None;
            self.reseau_items.clear();
        }
    }

    fn lancer_instantane_reseau(&mut self, rescan: bool) {
        let tx = self.reseau_tx.clone();
        network::instantane_async(rescan, move |ev| {
            let _ = tx.send(ev);
        });
    }

    /// Relance un scan Wi-Fi à la demande (une passe `--rescan yes`).
    fn reseau_scanner(&mut self) {
        if self.reseau_lecture {
            self.reseau_message =
                Some(("scan déjà en cours...".to_string(), false));
            self.maj_reseau_items();
            self.dirty = true;
            return;
        }
        if self.reseau_occupe.is_some() {
            self.reseau_message =
                Some(("une action est déjà en cours".to_string(), true));
            self.maj_reseau_items();
            self.dirty = true;
            return;
        }
        self.reseau_lecture = true;
        self.reseau_message = Some(("scan Wi-Fi en cours...".to_string(), false));
        self.maj_reseau_items();
        self.status = "SCAN RESEAU".to_string();
        self.dirty = true;
        self.lancer_instantane_reseau(true);
        println!("RESEAU scan");
    }

    /// Active la ligne filaire `idx` (Connecter / Déconnecter).
    fn reseau_activer_filaire(&mut self, idx: usize) {
        let Some(interface) = self
            .reseau_instantane
            .as_ref()
            .and_then(|instantane| instantane.filaires.get(idx))
            .cloned()
        else {
            return;
        };
        let action = network::action_filaire(&interface);
        let libelle = network::libelle_action_filaire(action);
        let demande = match action {
            network::ActionFilaire::Connecter => {
                network::ActionReseau::ConnecterFilaire(interface.device.clone())
            }
            network::ActionFilaire::Deconnecter => {
                network::ActionReseau::DeconnecterFilaire(interface.device.clone())
            }
        };
        self.reseau_lancer(demande, interface.device, libelle);
    }

    /// Active la ligne Wi-Fi `idx` : connexion, déconnexion, ou demande du
    /// mot de passe au clavier virtuel pour un réseau inconnu sécurisé.
    fn reseau_activer_wifi(&mut self, idx: usize) {
        let Some((wifi, device)) = self.reseau_instantane.as_ref().and_then(|instantane| {
            instantane.reseaux.get(idx).cloned().map(|wifi| {
                (
                    wifi,
                    instantane.wifi.as_ref().map(|iface| iface.device.clone()),
                )
            })
        }) else {
            return;
        };
        match network::action_wifi(&wifi) {
            network::ActionWifi::Deconnecter => {
                let Some(device) = device else {
                    self.reseau_message = Some((
                        "aucune interface Wi-Fi pour se déconnecter".to_string(),
                        true,
                    ));
                    self.maj_reseau_items();
                    self.dirty = true;
                    return;
                };
                self.reseau_lancer(
                    network::ActionReseau::DeconnecterWifi {
                        device,
                        ssid: wifi.ssid.clone(),
                    },
                    wifi.ssid,
                    "Déconnecter",
                );
            }
            network::ActionWifi::Connecter => {
                self.reseau_lancer(
                    network::ActionReseau::ConnecterWifi {
                        device,
                        ssid: wifi.ssid.clone(),
                        mot_de_passe: None,
                        connu: wifi.connu,
                    },
                    wifi.ssid,
                    "Connecter",
                );
            }
            network::ActionWifi::ConnecterAvecMotDePasse => {
                if let Some((en_cours, etape)) = self.reseau_occupe.as_ref() {
                    self.reseau_message = Some((
                        format!("une action est déjà en cours : {etape} ({en_cours})"),
                        true,
                    ));
                    self.maj_reseau_items();
                    self.dirty = true;
                    return;
                }
                let ssid = wifi.ssid.clone();
                self.reseau_invite = Some(InviteWifi {
                    ssid: ssid.clone(),
                    device,
                });
                self.reseau_message =
                    Some((format!("mot de passe Wi-Fi pour « {ssid} »"), false));
                self.maj_reseau_items();
                self.dirty = true;
                if !self.ouvrir_clavier_saisie("MOT DE PASSE WIFI") {
                    self.reseau_invite = None;
                    self.reseau_message =
                        Some(("clavier virtuel indisponible".to_string(), true));
                    self.maj_reseau_items();
                    self.dirty = true;
                }
                println!("RESEAU MDP ssid={ssid}");
            }
        }
    }

    /// Lance une action réseau (une seule à la fois) dans un fil de fond.
    fn reseau_lancer(
        &mut self,
        action: network::ActionReseau,
        cible: String,
        libelle: &'static str,
    ) {
        if let Some((en_cours, etape)) = self.reseau_occupe.as_ref() {
            self.reseau_message = Some((
                format!("une action est déjà en cours : {etape} ({en_cours})"),
                true,
            ));
            self.maj_reseau_items();
            self.dirty = true;
            return;
        }
        self.reseau_occupe = Some((cible.clone(), libelle.to_string()));
        self.reseau_message = Some((format!("{cible} : {libelle}"), false));
        self.maj_reseau_items();
        self.dirty = true;
        let tx = self.reseau_tx.clone();
        network::lancer_reseau_async(action, move |ev| {
            let _ = tx.send(ev);
        });
        println!("RESEAU ACTION cible={cible} action={libelle}");
    }

    /// Valide le mot de passe saisi pour un réseau Wi-Fi inconnu : il part
    /// directement dans la commande nmcli, puis l'invite est vidée (aucune
    /// copie conservée par l'overlay).
    fn soumettre_mot_de_passe_wifi(&mut self, mot_de_passe: String) {
        let Some(invite) = self.reseau_invite.take() else {
            return;
        };
        let cible = invite.ssid.clone();
        self.reseau_lancer(
            network::ActionReseau::ConnecterWifi {
                device: invite.device,
                ssid: invite.ssid,
                mot_de_passe: Some(mot_de_passe),
                connu: false,
            },
            cible,
            "Connecter",
        );
    }

    /// Draine les évènements réseau à chaque tour de boucle (même hors page,
    /// pour ne pas laisser les fils de fond bloqués sur le canal).
    fn rafraichir_reseau(&mut self) {
        while let Ok(ev) = self.reseau_rx.try_recv() {
            self.traiter_evenement_reseau(ev);
        }
    }

    fn traiter_evenement_reseau(&mut self, ev: network::Evenement) {
        let sur_page = self.page == Page::Reseau;
        match ev {
            network::Evenement::Instantane(resultat) => {
                self.reseau_lecture = false;
                if !sur_page {
                    return;
                }
                match resultat {
                    Ok(instantane) => {
                        let message_en_cours = self
                            .reseau_message
                            .as_ref()
                            .is_some_and(|(texte, _)| {
                                texte.starts_with("lecture du réseau")
                                    || texte.starts_with("scan Wi-Fi en cours")
                            });
                        if let Some(avertissement) = instantane.avertissement.clone() {
                            if self.reseau_occupe.is_none()
                                && (message_en_cours || self.reseau_message.is_none())
                            {
                                self.reseau_message =
                                    Some((format!("scan Wi-Fi : {avertissement}"), false));
                            }
                        } else if self.reseau_occupe.is_none() && message_en_cours {
                            self.reseau_message = None;
                        }
                        let nf = instantane.filaires.len();
                        let wifi = instantane
                            .wifi
                            .as_ref()
                            .map(|iface| iface.device.clone());
                        let nr = instantane.reseaux.len();
                        println!(
                            "RESEAU ETAT filaires={nf} wifi={wifi:?} reseaux={nr} avertissement={:?}",
                            instantane.avertissement
                        );
                        self.reseau_instantane = Some(instantane);
                    }
                    Err(err) => {
                        println!("RESEAU erreur: {err}");
                        self.reseau_message = Some((format!("réseau : {err}"), true));
                    }
                }
                self.maj_reseau_items();
                self.dirty = true;
            }
            network::Evenement::Etape { cible, libelle } => {
                if !sur_page {
                    return;
                }
                if self
                    .reseau_occupe
                    .as_ref()
                    .is_some_and(|(connu, _)| connu == &cible)
                {
                    self.reseau_occupe = Some((cible.clone(), libelle.clone()));
                }
                self.reseau_message = Some((format!("{cible} : {libelle}"), false));
                self.maj_reseau_items();
                self.dirty = true;
            }
            network::Evenement::ActionTerminee { cible, resultat } => {
                if !sur_page {
                    return;
                }
                if self
                    .reseau_occupe
                    .as_ref()
                    .is_some_and(|(connu, _)| connu == &cible)
                {
                    self.reseau_occupe = None;
                }
                match resultat {
                    Ok(ok) => {
                        println!("RESEAU FIN cible={cible} ok={ok}");
                        self.reseau_message = Some((format!("{cible} : {ok}"), false));
                    }
                    Err(err) => {
                        println!("RESEAU FIN cible={cible} erreur={err}");
                        self.reseau_message = Some((format!("{cible} : {err}"), true));
                    }
                }
                self.maj_reseau_items();
                self.dirty = true;
                self.reseau_lecture = true;
                self.lancer_instantane_reseau(false);
            }
        }
    }

    /* ---------- page AUDIO : sorties, entrées et applications (pactl) ---------- */

    /// Reconstruit les lignes de la page AUDIO (ou du choix de sortie d'une
    /// application). La sélection suit la même entrée quand elle existe
    /// encore (l'insertion d'un message ne la déplace pas).
    fn maj_audio_items(&mut self) {
        let mut items = Vec::new();
        if self.page == Page::AudioAppli {
            items.push(Entree::AudioAppliTitre);
            if self.audio_message.is_some() {
                items.push(Entree::AudioMessage);
            }
            let sorties = self
                .audio_instantane
                .as_ref()
                .map(|inst| inst.sorties.len())
                .unwrap_or(0);
            items.push(Entree::AudioSection("SORTIES"));
            if sorties == 0 {
                items.push(Entree::AudioVide("AUCUNE SORTIE AUDIO"));
            }
            for i in 0..sorties {
                items.push(Entree::AudioSortie(i));
            }
        } else if self.audio_instantane.is_some() {
            if self.audio_message.is_some() {
                items.push(Entree::AudioMessage);
            }
            let (sorties, entrees) = {
                let inst = self.audio_instantane.as_ref().unwrap();
                (inst.sorties.len(), inst.entrees.len())
            };
            items.push(Entree::AudioSection("SORTIES"));
            if sorties == 0 {
                items.push(Entree::AudioVide("AUCUNE SORTIE AUDIO"));
            }
            for i in 0..sorties {
                items.push(Entree::AudioSortie(i));
            }
            items.push(Entree::AudioSection("ENTRÉES"));
            if entrees == 0 {
                items.push(Entree::AudioVide("AUCUNE ENTREE AUDIO"));
            }
            for i in 0..entrees {
                items.push(Entree::AudioEntree(i));
            }
            let groupes = self.audio_groupes.len();
            items.push(Entree::AudioSection("APPLICATIONS"));
            if groupes == 0 {
                items.push(Entree::AudioVide("AUCUNE APPLICATION AUDIO"));
            }
            for i in 0..groupes {
                items.push(Entree::AudioAppli(i));
            }
        } else {
            if self.audio_message.is_some() {
                items.push(Entree::AudioMessage);
            }
            items.push(Entree::AudioVide("AUDIO INDISPONIBLE"));
        }
        let ancien = self.audio_items.get(self.selected).copied();
        self.audio_items = items;
        if let Some(e) = ancien {
            if let Some(pos) = self.audio_items.iter().position(|x| *x == e) {
                self.selected = pos;
            }
        }
        let n = self.audio_items.len();
        if self.selected >= n {
            self.selected = n.saturating_sub(1);
        }
        if n > 0 && !self.audio_items[self.selected].selectionnable() {
            if let Some(i) = self.audio_items.iter().position(|e| e.selectionnable()) {
                self.selected = i;
            }
        }
    }

    /// Ouvre la page OPTIONS AUDIO (accueil ou banc `--focus audio`).
    fn entrer_audio(&mut self) {
        self.arreter_audio();
        self.page = Page::Audio;
        self.pdep = None;
        self.reg_top = 0;
        self.selected = 0;
        self.arme = None;
        self.audio_instantane = None;
        self.audio_groupes.clear();
        self.audio_message = Some(("lecture de l'audio...".to_string(), false));
        self.maj_audio_items();
        self.rafraichir_audio();
        self.selected = self.premier_action();
        self.status = "OPTIONS AUDIO".to_string();
        self.dirty = true;
        println!("PAGE AUDIO");
    }

    fn arreter_audio(&mut self) {
        self.audio_appli_nom = None;
        self.audio_message = None;
    }

    fn quitter_audio_si_besoin(&mut self, ancienne: Page, nouvelle: Page) {
        let dans = |p: Page| matches!(p, Page::Audio | Page::AudioAppli);
        if dans(ancienne) && !dans(nouvelle) {
            self.arreter_audio();
            self.audio_items.clear();
        }
    }

    /// Relit l'audio du poste (pactl, ~20 ms) et reconstruit la page si elle
    /// est affichée. Appelé à l'entrée, après une action et une fois par
    /// seconde tant que la page est visible (les flux applicatifs vont et
    /// viennent pendant qu'on regarde la page).
    fn rafraichir_audio(&mut self) {
        let sur_page = matches!(self.page, Page::Audio | Page::AudioAppli);
        match audio::lire_instantane() {
            Ok(instantane) => {
                let change = self.audio_instantane.as_ref() != Some(&instantane);
                self.audio_instantane = Some(instantane);
                self.audio_groupes = audio::grouper_applications(
                    &self.audio_instantane.as_ref().unwrap().applications,
                );
                let mut reconstruire = change;
                if self
                    .audio_message
                    .as_ref()
                    .is_some_and(|(texte, _)| texte.starts_with("lecture de l'audio"))
                {
                    self.audio_message = None;
                    reconstruire = true;
                }
                if self.page == Page::AudioAppli {
                    let disparue = self.audio_appli_nom.as_ref().is_some_and(|nom| {
                        !self.audio_groupes.iter().any(|g| &g.nom == nom)
                    });
                    if disparue {
                        if let Some(nom) = self.audio_appli_nom.take() {
                            self.page = Page::Audio;
                            self.audio_message =
                                Some((format!("application terminée : {nom}"), false));
                            reconstruire = true;
                            println!("AUDIO appli disparue {nom}");
                        }
                    }
                }
                if sur_page && reconstruire {
                    self.maj_audio_items();
                    self.dirty = true;
                }
                if change {
                    if let Some(inst) = &self.audio_instantane {
                        println!(
                            "AUDIO ETAT sorties={} entrees={} applis={} defaut={}",
                            inst.sorties.len(),
                            inst.entrees.len(),
                            inst.applications.len(),
                            inst.sortie_defaut
                        );
                    }
                }
            }
            Err(err) => {
                if sur_page {
                    let message = format!("audio : {err}");
                    if self.audio_message.as_ref() != Some(&(message.clone(), true)) {
                        println!("AUDIO erreur: {err}");
                        self.audio_message = Some((message, true));
                        self.maj_audio_items();
                        self.dirty = true;
                    }
                }
            }
        }
    }

    /// Ouvre la page de choix de sortie pour une application.
    fn entrer_audio_appli(&mut self, idx: usize) {
        let Some(groupe) = self.audio_groupes.get(idx).cloned() else {
            return;
        };
        self.audio_appli_nom = Some(groupe.nom.clone());
        self.page = Page::AudioAppli;
        self.pdep = None;
        self.reg_top = 0;
        self.arme = None;
        self.audio_message = None;
        self.maj_audio_items();
        let mut sel = self.premier_action();
        if let (Some(sink), Some(inst)) = (groupe.sink, self.audio_instantane.as_ref()) {
            if let Some(pos) = self.audio_items.iter().position(|e| match e {
                Entree::AudioSortie(i) => inst.sorties.get(*i).is_some_and(|s| s.index == sink),
                _ => false,
            }) {
                sel = pos;
            }
        }
        self.selected = sel;
        self.status = format!("SORTIE: {}", groupe.nom);
        self.dirty = true;
        println!("PAGE AUDIO APPLI {} (sink={:?})", groupe.nom, groupe.sink);
    }

    /// Retour de la page de choix de sortie vers OPTIONS AUDIO, curseur sur
    /// l'application quittée.
    fn retour_audio(&mut self) {
        let nom = self.audio_appli_nom.take();
        self.page = Page::Audio;
        self.pdep = None;
        self.reg_top = 0;
        self.arme = None;
        self.maj_audio_items();
        if let Some(nom) = nom {
            if let Some(idx) = self.audio_groupes.iter().position(|g| g.nom == nom) {
                if let Some(pos) = self
                    .audio_items
                    .iter()
                    .position(|e| *e == Entree::AudioAppli(idx))
                {
                    self.selected = pos;
                }
            }
            self.status = "OPTIONS AUDIO".to_string();
        }
        println!("AUDIO retour application");
    }

    /// Place le curseur sur une sortie précise après reconstruction.
    fn audio_selectionner_sortie(&mut self, nom: &str) {
        let idx = self.audio_instantane.as_ref().and_then(|inst| {
            inst.sorties.iter().position(|s| s.name == nom)
        });
        if let Some(idx) = idx {
            self.maj_audio_items();
            if let Some(pos) = self
                .audio_items
                .iter()
                .position(|e| *e == Entree::AudioSortie(idx))
            {
                self.selected = pos;
            }
            self.dirty = true;
        }
    }

    fn audio_selectionner_entree(&mut self, nom: &str) {
        let idx = self.audio_instantane.as_ref().and_then(|inst| {
            inst.entrees.iter().position(|e| e.name == nom)
        });
        if let Some(idx) = idx {
            self.maj_audio_items();
            if let Some(pos) = self
                .audio_items
                .iter()
                .position(|e| *e == Entree::AudioEntree(idx))
            {
                self.selected = pos;
            }
            self.dirty = true;
        }
    }

    /// A sur une sortie : par défaut sur la page AUDIO, destination de
    /// l'application ouverte sur la page SORTIE.
    fn audio_activer_sortie(&mut self, idx: usize) {
        let Some(sortie) = self
            .audio_instantane
            .as_ref()
            .and_then(|inst| inst.sorties.get(idx))
            .cloned()
        else {
            return;
        };
        let ttf = self.police.is_some();
        let libelle = texte_dynamique(ttf, &sortie.libelle());
        if self.page == Page::AudioAppli {
            let Some(nom) = self.audio_appli_nom.clone() else {
                self.retour_audio();
                return;
            };
            let Some(groupe) = self
                .audio_groupes
                .iter()
                .find(|g| g.nom == nom)
                .cloned()
            else {
                self.retour_audio();
                return;
            };
            if groupe.sink == Some(sortie.index) {
                self.status = format!("{nom}: DEJA SUR CETTE SORTIE");
                self.audio_message =
                    Some((format!("{nom} : déjà sur {libelle}"), false));
                self.maj_audio_items();
                self.dirty = true;
                return;
            }
            let indices = groupe.indices.clone();
            match audio::deplacer_flux(&indices, &sortie.name) {
                Ok(_) => {
                    println!(
                        "AUDIO APPLI {nom} -> {} ({})",
                        sortie.libelle(),
                        sortie.name
                    );
                    self.audio_message =
                        Some((format!("{nom} : {libelle}"), false));
                    self.rafraichir_audio();
                    self.retour_audio();
                    self.status = format!("{nom}: {libelle}");
                }
                Err(err) => {
                    println!("AUDIO FIN appli={nom} erreur={err}");
                    self.audio_message = Some((format!("{nom} : {err}"), true));
                    self.maj_audio_items();
                    self.status = format!("AUDIO KO: {err}");
                    self.dirty = true;
                }
            }
            return;
        }
        let (defaut, ancien_index) = self
            .audio_instantane
            .as_ref()
            .map(|inst| {
                (
                    inst.sortie_defaut.clone(),
                    inst.sorties
                        .iter()
                        .find(|s| s.name == inst.sortie_defaut)
                        .map(|s| s.index),
                )
            })
            .unwrap_or((String::new(), None));
        if defaut == sortie.name {
            self.status = "DEJA PAR DEFAUT".to_string();
            self.audio_message =
                Some((format!("{libelle} : déjà par défaut"), false));
            self.maj_audio_items();
            self.dirty = true;
            return;
        }
        println!("AUDIO ACTION sortie={} ({})", sortie.libelle(), sortie.name);
        match audio::definir_sortie_defaut(&sortie.name, ancien_index) {
            Ok(ok) => {
                self.status = format!("SORTIE: {libelle}");
                self.audio_message =
                    Some((format!("{libelle} : {ok}"), false));
                self.rafraichir_audio();
                self.audio_selectionner_sortie(&sortie.name);
                println!("AUDIO FIN sortie={} ok={ok}", sortie.name);
            }
            Err(err) => {
                println!("AUDIO FIN sortie={} erreur={err}", sortie.name);
                self.status = format!("AUDIO KO: {err}");
                self.audio_message = Some((format!("{libelle} : {err}"), true));
                self.maj_audio_items();
                self.dirty = true;
            }
        }
    }

    /// A sur une entrée : entrée par défaut du poste.
    fn audio_activer_entree(&mut self, idx: usize) {
        let Some(entree) = self
            .audio_instantane
            .as_ref()
            .and_then(|inst| inst.entrees.get(idx))
            .cloned()
        else {
            return;
        };
        let ttf = self.police.is_some();
        let libelle = texte_dynamique(ttf, &entree.libelle());
        let (defaut, ancien_index) = self
            .audio_instantane
            .as_ref()
            .map(|inst| {
                (
                    inst.entree_defaut.clone(),
                    inst.entrees
                        .iter()
                        .find(|e| e.name == inst.entree_defaut)
                        .map(|e| e.index),
                )
            })
            .unwrap_or((String::new(), None));
        if defaut == entree.name {
            self.status = "DEJA PAR DEFAUT".to_string();
            self.audio_message =
                Some((format!("{libelle} : déjà par défaut"), false));
            self.maj_audio_items();
            self.dirty = true;
            return;
        }
        println!("AUDIO ACTION entree={} ({})", entree.libelle(), entree.name);
        match audio::definir_entree_defaut(&entree.name, ancien_index) {
            Ok(ok) => {
                self.status = format!("ENTREE: {libelle}");
                self.audio_message =
                    Some((format!("{libelle} : {ok}"), false));
                self.rafraichir_audio();
                self.audio_selectionner_entree(&entree.name);
                println!("AUDIO FIN entree={} ok={ok}", entree.name);
            }
            Err(err) => {
                println!("AUDIO FIN entree={} erreur={err}", entree.name);
                self.status = format!("AUDIO KO: {err}");
                self.audio_message = Some((format!("{libelle} : {err}"), true));
                self.maj_audio_items();
                self.dirty = true;
            }
        }
    }

    /// Lit l'état du scan automatique pour l'overlay `--attente`.
    fn rafraichir_attente(&mut self) {
        if self.scan_vu_at.elapsed() < Duration::from_millis(150) {
            return;
        }
        self.scan_vu_at = Instant::now();
        let chemin = self
            .attente_chemin
            .clone()
            .unwrap_or_else(btscan::chemin_etat);
        let etat = btscan::EtatScan::lire_depuis(&chemin);
        let etat = etat.filter(|e| {
            btscan::process_vivant(e.pid)
                || matches!(e.phase, btscan::Phase::Connecte | btscan::Phase::Arrete)
        });
        if etat != self.scan_etat {
            if let Some(e) = &etat {
                println!(
                    "BT ATTENTE phase={} nom={} trouves={}",
                    e.phase.cle(),
                    e.nom,
                    e.trouves
                );
            }
            self.scan_etat = etat;
            self.dirty = true;
        }
    }

    /// Position de la page dans le cycle (une catégorie appartient à
    /// l'accueil, les pages FENETRE / FENETRES à celle qui les a ouvertes :
    /// c'est elle qui s'allume).
    fn page_cycle(&self) -> usize {
        let base = match self.page {
            Page::Fenetres | Page::Fenetre => self.fen_retour,
            Page::Categorie(_)
            | Page::Manettes
            | Page::Manette
            | Page::Reseau
            | Page::Audio
            | Page::AudioAppli => Page::Accueil,
            p => p,
        };
        ORDRE_PAGES.iter().position(|p| *p == base).unwrap_or(0)
    }

    /// Suivi de page en bas : un **rond** par page de premier niveau, le
    /// courant plein et un peu plus gros, les autres en `rail`.
    fn points_pages(&self, cv: &mut Canvas, x_centre: i32, y: i32) {
        const D: i32 = 9;
        const GAP: i32 = 9;
        let n = ORDRE_PAGES.len() as i32;
        let actif = self.page_cycle() as i32;
        let mut x = x_centre - (n * D + (n - 1) * GAP) / 2;
        for i in 0..n {
            if i == actif {
                cv.rrect(x - 2, y - 2, D + 4, D + 4, (D + 4) / 2, self.th.accent);
            } else {
                cv.rrect(x, y, D, D, D / 2, self.th.rail);
            }
            x += D + GAP;
        }
    }

    /// Index de l'en-tête de fenêtre dans la page courante (il est en tête).
    fn index_entete(&self) -> Option<usize> {
        self.liste()
            .iter()
            .position(|e| matches!(e, Entree::Fenetre))
    }

    /// Une fenêtre active est-elle annoncée ? Le script KWin envoie une info
    /// **entièrement vide** quand il rejette la fenêtre active (pas de
    /// `normalWindow`, `skipTaskbar`…), pas une fenêtre réelle sans titre :
    /// Project Midas (titre SDL vide, classe `ProjectMidas`) passait donc pour
    /// « aucune fenêtre » — l'overlay annonçait « AUCUNE FENETRE » et s'ouvrait
    /// sur APPLICATIONS alors que le jeu tournait au premier plan (constaté
    /// 20/11/2026).
    fn a_fenetre(&self) -> bool {
        fenetre_annoncee(&self.win.caption, &self.win.class)
    }

    /// Un `Info` de KWin est-il déjà arrivé dans cette instance ? Distinct de
    /// « une fenêtre est active » : une info **vide** prouve aussi que le
    /// script tourne.
    fn recu_info(&self) -> bool {
        self.win_etat
            .as_ref()
            .and_then(|st| st.lock().ok().map(|p| p.recu))
            .unwrap_or(false)
    }

    /// Le script KWin pousse-t-il **encore** ? Il envoie un `Info` toutes les
    /// 300 ms : plusieurs secondes de silence signifient « script parti »
    /// (KWin redémarré), alors que `recu` reste vrai pour toujours.
    fn info_fraiche(&self) -> bool {
        self.win_etat
            .as_ref()
            .and_then(|st| st.lock().ok())
            .and_then(|p| p.dernier)
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
    }

    /// (Re)charge `wininfo.js` dans KWin alors qu'aucun `Info` n'est jamais
    /// arrivé (script non chargé au démarrage, KWin redémarré). Appelé
    /// **panneau caché**, une fois par minute : sans lui, le résident restait
    /// aveugle pour toute la session — plus de nom de fenêtre ni de logo, et
    /// la page d'ouverture retombait sur APPLICATIONS.
    fn relancer_wininfo(&mut self) {
        let Some(chemin) = script_instance("wininfo.js", &self.bus) else {
            return;
        };
        // une tentative précédente restée muette ne doit pas s'empiler dans
        // KWin : un script par minute pendant des jours, non merci
        let ancien = self.kwin_retry_plugin.take();
        let plugin = self.nom_plugin("wininfo");
        let ok = match self.kbus.as_ref() {
            Some(kbus) => {
                if let Some(a) = &ancien {
                    let _ = kbus.decharger(a);
                }
                kbus.demarrer_wininfo(&chemin, &plugin)
            }
            None => return,
        };
        if ok {
            self.kwin_retry_plugin = Some(plugin.clone());
            self.plugins.push(plugin);
        }
        println!("KWIN info={} (relance)", if ok { "active" } else { "refusee" });
    }

    /// Premier index sélectionnable qui n'est **pas** l'en-tête : une page
    /// s'ouvre sur son contenu, l'en-tête reste atteignable par le haut.
    fn premier_action(&self) -> usize {
        self.liste()
            .iter()
            .position(|e| e.selectionnable() && !matches!(e, Entree::Fenetre))
            .unwrap_or(0)
    }

    /// Index sélectionnable suivant/précédent : les séparateurs sont sautés.
    /// Sans entrée sélectionnable, on reste où on est.
    fn pas_selectable(&self, depuis: usize, sens: i32) -> usize {
        let l = self.liste();
        let n = l.len();
        if n == 0 {
            return depuis;
        }
        let mut i = depuis;
        for _ in 0..n {
            i = if sens > 0 {
                (i + 1) % n
            } else if i == 0 {
                n - 1
            } else {
                i - 1
            };
            if l[i].selectionnable() {
                return i;
            }
        }
        depuis
    }

    /// MODE SOURIS : actif -> on l'arrête ; inactif -> on le lance **sans
    /// fermer le panneau** (gpad-mouse ne grabbe pas la manette ; pendant que
    /// le panneau est ouvert, c'est notre grab qui le rend muet, il reprend à
    /// la fermeture).
    fn mouse_toggle(&mut self) {
        let nom = nom_binaire("MOUSE", "gpad-mouse");
        if processus_actif(&nom) {
            let n = arreter_processus(&nom);
            self.mouse_active = false;
            self.status = format!("MODE SOURIS: ARRETE ({n})");
            println!("MOUSE STOP {nom} ({n})");
        } else {
            // Socket du résident : en mode souris c'est `gpad-mouse` qui tient
            // la manette, donc le déclencheur ne voit plus Home. Au premier
            // appui il prête la manette et demande le panneau par ce socket ;
            // sans le chemin il ne pouvait rien demander et il fallait appuyer
            // une SECONDE fois pour que le déclencheur voie Home (constaté le
            // 25/11/2026). `ipc_attente` couvre le cas où le bind n'a pas
            // encore eu lieu.
            let ipc = self.ipc_path.clone().or_else(|| self.ipc_attente.clone());
            match ipc {
                Some(sock) => lancer_script("MOUSE", &["--ipc", &sock]),
                None => lancer_script("MOUSE", &[]),
            }
            self.mouse_active = true;
            self.status = "MODE SOURIS: ACTIF".to_string();
            println!("MOUSE START {nom}");
        }
        // Le panneau se ferme dans les deux sens (demande du 25/11/2026) : en
        // entrant, il rend son grab à `gpad-mouse` (qui le retente toutes les
        // 0,5 s) au lieu de laisser l'utilisateur fermer à la main ; en
        // sortant, le pointeur rend la manette et rien ne reste à l'écran.
        self.request_close();
    }

    /// CLAVIER VIRTUEL (depuis le panneau) : on garde la manette **et** le
    /// grab, on efface le panneau et on passe directement au clavier — aucun
    /// exec, aucun transfert de grab.
    fn clavier_virtuel(&mut self) {
        println!("CLAVIER (depuis le panneau)");
        let node = self.pad_path.clone().unwrap_or_default();
        self.ouvrir_clavier(&node);
    }

    /// Ouvre le clavier en **saisie interne** (mot de passe Wi-Fi) sans
    /// effacer le panneau : les touches composent le texte dans le clavier,
    /// pas dans la fenêtre active. Retourne faux si aucune manette n'est tenue.
    fn ouvrir_clavier_saisie(&mut self, titre: &str) -> bool {
        if self.kbd_ouvert {
            return false;
        }
        if self.pad.is_none() {
            if let Some(path) = self.pad_path.clone() {
                self.detecter_manette(&path);
                self.grab_pad(&path);
            }
        }
        if self.pad.is_none() {
            eprintln!("clavier : aucune manette");
            return false;
        }
        if let Some(c) = &mut self.clavier {
            c.relacher();
        }
        self.kbd_saisie = true;
        self.kbd_saisie_titre = titre.to_string();
        self.kbd_ouvert = true;
        self.closing = false;
        self.derniere_activite = Instant::now();
        self.creer_surface_clavier();
        if self.kbd_configured {
            self.pret_clavier();
        }
        println!("KBD OPEN saisie ({titre})");
        let _ = std::io::stdout().flush();
        true
    }

    /* ---------- clavier virtuel (surface dédiée) ---------- */

    /// Ouvre le clavier : grab de la manette (si elle n'est pas déjà tenue) et
    /// surface plein écran transparente. La table est construite au premier
    /// `configure` (elle a besoin de la taille de l'écran).
    fn ouvrir_clavier(&mut self, node: &str) {
        if self.kbd_ouvert {
            return;
        }
        if self.visible {
            // panneau ouvert : on l'efface sans animation — la manette reste
            // tenue, c'est le même processus et le même grab
            self.visible = false;
            self.closing = false;
            self.slid_in = true;
            self.anim = None;
            self.fondu = None;
            self.opacite = 0.0;
            self.off = self.panel_w;
            self.dirty = true;
        }
        if !node.is_empty() && self.pad.is_none() {
            self.detecter_manette(node);
            self.grab_pad(node);
        }
        if self.pad.is_none() {
            eprintln!("clavier : aucune manette");
            return;
        }
        if let Some(c) = &mut self.clavier {
            c.relacher();
        }
        self.kbd_ouvert = true;
        self.closing = false;
        self.derniere_activite = Instant::now();
        self.creer_surface_clavier();
        if self.kbd_configured {
            self.pret_clavier();
        }
        println!("KBD OPEN {node}");
        let _ = std::io::stdout().flush();
    }

    /// Surface overlay **de la taille du panneau**, transparente. Le premier
    /// `configure` est demandé plein écran uniquement pour apprendre la taille
    /// logique de l'écran ; on rétrécit ensuite à la taille du panneau et on le
    /// déplace par **marges layer-shell** (ancré en haut à gauche, donc marges
    /// positives — KWin n'ignore que les négatives).
    ///
    /// Pourquoi pas une surface plein écran avec le panneau dessiné dedans : à
    /// chaque nouveau tampon KWin fait `im.convertTo()` sur **toute l'image**
    /// (`GLTexture::update`) — 3,7 M pixels par image en 1440p, mesuré comme
    /// la cause des saccades du déplacement ; un tampon de la taille du panneau
    /// fait 14 fois moins de travail, et un déplacement ne change même pas de
    /// tampon.
    fn creer_surface_clavier(&mut self) {
        if self.kbd_surface.is_some() {
            return;
        }
        let (Some(compositor), Some(layer_shell)) =
            (self.compositor.clone(), self.layer_shell.clone())
        else {
            eprintln!("clavier : compositeur wayland absent");
            return;
        };
        let surface = compositor.create_surface(&self.qh, KbdSurf);
        let layer = layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Overlay,
            "gpad-clavier".to_string(),
            &self.qh,
            KbdSurf,
        );
        layer.set_anchor(
            zwlr_layer_surface_v1::Anchor::Top
                | zwlr_layer_surface_v1::Anchor::Bottom
                | zwlr_layer_surface_v1::Anchor::Left
                | zwlr_layer_surface_v1::Anchor::Right,
        );
        layer.set_size(0, 0); // 0 = toute la surface disponible
        layer.set_exclusive_zone(-1);
        // jamais le focus clavier : la frappe va à la fenêtre active
        layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        let region = compositor.create_region(&self.qh, ());
        surface.set_input_region(Some(&region)); // la souris traverse
        region.destroy();
        surface.commit();
        self.kbd_surface = Some(surface);
        self.kbd_layer = Some(layer);
        self.kbd_configured = false;
    }

    /// Phase 2 : la surface passe de « plein écran de sonde » à la taille du
    /// panneau, ancrée en haut à gauche, posée à la position mémorisée.
    fn reduire_surface_clavier(&mut self) {
        let Some(c) = &self.clavier else { return };
        let (pw, ph) = c.taille();
        if pw <= 0 || ph <= 0 {
            return;
        }
        let (x, y) = c.position();
        let (Some(layer), Some(surface)) = (self.kbd_layer.as_ref(), self.kbd_surface.as_ref())
        else {
            return;
        };
        layer.set_anchor(zwlr_layer_surface_v1::Anchor::Top | zwlr_layer_surface_v1::Anchor::Left);
        layer.set_size(pw as u32, ph as u32);
        // ordre du protocole : top, right, bottom, left (pas celui du CSS)
        layer.set_margin(y.max(0), 0, 0, x.max(0));
        surface.commit();
        self.kbd_configured = false;
        println!("KBD surface {pw}x{ph} pos=({x},{y})");
    }

    /// Déplacement : seules les marges changent, donc **aucun tampon n'est
    /// renvoyé** (KWin repose l'item, sans reconvertir d'image).
    ///
    /// Cadencé par `wl_surface.frame` : au plus un envoi par image affichée.
    /// Sans ça, la manette émet 60 à 250 fois par seconde et KWin ré-arrange
    /// plus vite qu'il ne dessine — le mouvement paraît irrégulier. Si le
    /// compositeur ne rend pas la main (surface sans frame), on n'attend pas :
    /// au-delà de 100 ms on déplace quand même (jamais de clavier figé).
    fn placer_surface_clavier(&mut self) {
        let Some(c) = &self.clavier else { return };
        let (x, y) = c.position();
        let (Some(layer), Some(surface)) = (self.kbd_layer.as_ref(), self.kbd_surface.as_ref())
        else {
            return;
        };
        // ordre du protocole : top, right, bottom, left (pas celui du CSS)
        layer.set_margin(y.max(0), 0, 0, x.max(0));
        surface.commit();
        self.kbd_bouge = true;
    }

    fn detruire_surface_clavier(&mut self) {
        if let Some(l) = self.kbd_layer.take() {
            l.destroy();
        }
        if let Some(s) = self.kbd_surface.take() {
            s.destroy();
        }
        for b in self.kbd_buffers.drain(..) {
            unsafe { libc::munmap(b.ptr as *mut libc::c_void, b.len) };
            b.buffer.destroy();
        }
        self.kbd_free.clear();
        // la sonde plein écran sera refaite : l'écran a pu changer de taille
        self.kbd_ecran = (0, 0);
        self.kbd_size = (0, 0);
    }

    fn alloc_kbd_buffers(&mut self) {
        let Some(shm) = self.shm.clone() else { return };
        let (w, h) = self.kbd_size;
        if w <= 0 || h <= 0 {
            return;
        }
        for b in self.kbd_buffers.drain(..) {
            unsafe { libc::munmap(b.ptr as *mut libc::c_void, b.len) };
            b.buffer.destroy();
        }
        self.kbd_free.clear();
        let stride = w * 4;
        let len = (stride * h) as usize;
        let max = 64 << 20;
        for idx in 0..2usize {
            let name = c"gpad-clavier-shm";
            let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
            if fd < 0 {
                eprintln!("memfd_create: {}", std::io::Error::last_os_error());
                return;
            }
            if len > max || unsafe { libc::ftruncate(fd, len as i64) } < 0 {
                eprintln!("ftruncate: {}", std::io::Error::last_os_error());
                unsafe { libc::close(fd) };
                return;
            }
            let ptr = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    fd,
                    0,
                )
            };
            if ptr == libc::MAP_FAILED {
                eprintln!("mmap: {}", std::io::Error::last_os_error());
                unsafe { libc::close(fd) };
                return;
            }
            let pool =
                shm.create_pool(unsafe { BorrowedFd::borrow_raw(fd) }, len as i32, &self.qh, ());
            let buffer = pool.create_buffer(
                0,
                w,
                h,
                stride,
                wayland_client::protocol::wl_shm::Format::Argb8888,
                &self.qh,
                KbdBuf(idx),
            );
            pool.destroy();
            unsafe { libc::close(fd) };
            self.kbd_buffers.push(ShmBuffer {
                buffer,
                ptr: ptr as *mut u8,
                len,
            });
            self.kbd_free.push(idx);
        }
        self.kbd_dirty = true;
    }

    /// Construit (ou replace) le clavier une fois la taille d'écran connue.
    fn pret_clavier(&mut self) {
        if !self.kbd_ouvert {
            return;
        }
        let ecran = self.kbd_ecran;
        let (lw, lh) = ecran;
        if lw <= 0 || lh <= 0 {
            return;
        }
        let saisie = self.kbd_saisie;
        let titre = self.kbd_saisie_titre.clone();
        if let Some(c) = &mut self.clavier {
            // rouvert : on garde l'injection (le clavier noyau coûte 350 ms)
            c.ecran(ecran);
            if saisie {
                c.saisir(&titre);
            } else {
                c.fin_saisie();
            }
            if let Some((x, y)) = lire_pos_clavier() {
                c.placer(x, y);
            }
            println!("KBD repris pos={:?}", c.position());
        } else {
            let (layout, variant) = clavier::layout_session();
            let rangees = match clavier::charger(&layout, &variant) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("clavier : {e}");
                    self.fermer_clavier();
                    return;
                }
            };
            let mut c = clavier::Clavier::neuf(rangees, &layout, &variant, ecran);
            if saisie {
                c.saisir(&titre);
            } else {
                c.preparer_injection();
            }
            if let Some((x, y)) = lire_pos_clavier() {
                c.placer(x, y);
            }
            println!(
                "KBD {layout}/{variant} ecran={lw}x{lh} pos={:?}",
                c.position()
            );
            self.clavier = Some(c);
        }
        self.kbd_dirty = true;
    }

    fn draw_clavier(&mut self) {
        // `kbd_dirty` n'est ARMÉ qu'une fois l'image envoyée : sans tampon
        // libre on revient au tour suivant (sinon la frame serait perdue)
        if !self.kbd_configured || self.kbd_buffers.is_empty() {
            return;
        }
        let Some(idx) = self.kbd_free.pop() else { return };
        let (w, h) = self.kbd_size;
        let (ptr, len) = {
            let b = &self.kbd_buffers[idx];
            (b.ptr, b.len)
        };
        let buffer = self.kbd_buffers[idx].buffer.clone();
        let pixels =
            unsafe { std::slice::from_raw_parts_mut(ptr as *mut u32, len / 4) };
        // le tampon EST le panneau : tout repeindre coûte ~0,3 ms et rend le
        // déplacement gratuit (il ne change pas de tampon du tout)
        pixels.fill(0);
        if let Some(c) = &self.clavier {
            let mut cv = Canvas {
                px: pixels,
                w: w as usize,
                h: h as usize,
                police: self.police.as_ref(),
                ox: 0,
                clip: None,
            };
            c.dessiner(&mut cv);
        }
        if let Some(surface) = &self.kbd_surface {
            surface.attach(Some(&buffer), 0, 0);
            surface.damage_buffer(0, 0, w, h);
            surface.commit();
        }
        self.kbd_dirty = false;
    }

    fn tick_clavier(&mut self) {
        if !self.kbd_ouvert {
            return;
        }
        let (bouge, change) = {
            let Some(c) = &mut self.clavier else { return };
            (c.bouger(), c.tick())
        };
        if change {
            self.kbd_dirty = true;
        }
        if bouge {
            self.placer_surface_clavier();
        }
    }

    fn clavier_anime(&self) -> bool {
        self.kbd_ouvert && self.clavier.as_ref().is_some_and(|c| c.anime())
    }

    fn clavier_bouge(&self) -> bool {
        self.kbd_ouvert
            && self
                .clavier
                .as_ref()
                .is_some_and(|c| c.mouvement_actif())
    }

    /// Ferme le clavier : touches relâchées, position mémorisée, surface
    /// détruite (aucune surface plein écran ne reste posée sur le bureau),
    /// manette rendue.
    fn fermer_clavier(&mut self) {
        if !self.kbd_ouvert {
            return;
        }
        if self.kbd_saisie {
            // saisie interne : on annule et on revient au panneau, qui n'a
            // jamais été effacé
            if let Some(c) = &mut self.clavier {
                c.fin_saisie();
                c.relacher();
            }
            self.fermer_saisie_clavier();
            self.reseau_invite = None;
            self.reseau_message = Some(("connexion Wi-Fi annulée".to_string(), false));
            self.maj_reseau_items();
            self.dirty = true;
            println!("RESEAU MDP annule");
            return;
        }
        self.kbd_ouvert = false;
        self.kbd_dirty = false;
        if let Some(c) = &mut self.clavier {
            c.relacher();
            let (x, y) = c.position();
            ecrire_pos_clavier(x, y);
        }
        self.detruire_surface_clavier();
        self.cacher();
        // lancé par `--clavier` (repli du déclencheur) : un seul usage par
        // processus, sinon chaque appui laisserait un overlay orphelin
        if !self.resident {
            self.running = false;
        }
    }

    /// Referme le clavier de saisie interne sans fermer le panneau et sans
    /// toucher à l'état de l'invite (l'appelant a traité validation/annulation).
    fn fermer_saisie_clavier(&mut self) {
        self.kbd_ouvert = false;
        self.kbd_saisie = false;
        self.kbd_dirty = false;
        if let Some(c) = &mut self.clavier {
            c.relacher();
            let (x, y) = c.position();
            ecrire_pos_clavier(x, y);
        }
        self.detruire_surface_clavier();
        self.dirty = true;
    }

    /// Vérifie après chaque tour si la saisie interne est validée (R2) ou
    /// annulée (Rond/Échap). Un mot de passe vide est refusé sans fermer.
    fn verifier_saisie_clavier(&mut self) {
        if !self.kbd_ouvert || !self.kbd_saisie {
            return;
        }
        let (validee, annulee, vide) = match self.clavier.as_ref() {
            Some(c) => (
                c.est_validee(),
                c.est_annulee(),
                c.saisie_courante().is_empty(),
            ),
            None => return,
        };
        if !validee && !annulee {
            return;
        }
        if validee && vide {
            if let Some(c) = &mut self.clavier {
                c.annuler_validation();
            }
            self.reseau_message =
                Some(("mot de passe vide : saisissez-le ou annulez (Rond)".to_string(), true));
            self.maj_reseau_items();
            self.dirty = true;
            return;
        }
        let mot = self
            .clavier
            .as_mut()
            .and_then(|c| c.fin_saisie())
            .unwrap_or_default();
        self.fermer_saisie_clavier();
        if validee {
            self.soumettre_mot_de_passe_wifi(mot);
        } else {
            self.reseau_invite = None;
            self.reseau_message = Some(("connexion Wi-Fi annulée".to_string(), false));
            self.maj_reseau_items();
            self.dirty = true;
            println!("RESEAU MDP annule");
        }
    }

    fn apply(&mut self, a: Action) {
        self.nav_count += 1;
        let avant = (self.page, self.selected);
        self.apply_menu(a);
        // bouger dans la liste désarme « FERMER » : on ne tue jamais par
        // inadvertance après avoir navigué
        if (self.page, self.selected) != avant {
            self.arme = None;
        }
        self.dirty = true;
        let _ = std::io::stdout().flush();
    }

    /// Un cran de réglage sur la ligne sélectionnée, appliqué **tout de
    /// suite** (aucune validation). Les valeurs butent aux extrémités :
    /// un curseur ne repart pas à zéro tout seul.
    fn regler(&mut self, sens: i32) {
        let entree = self.liste()[self.selected];
        match entree {
            Entree::Volume => self.set_vol(self.vol + 5 * sens),
            Entree::VolumeJeu => self.regler_flux(Cible::Jeu, 5 * sens),
            Entree::VolumeApp => self.regler_flux(Cible::App, 5 * sens),
            // action ponctuelle : rien à régler au curseur
            Entree::Basculer | Entree::FermerAppli => {}
            // séparateur / lignes d'état : jamais réglées au curseur
            Entree::Titre(_) | Entree::ScanEtat | Entree::ScanTrouves => {}
            Entree::Fps => {
                let max = FPS_OPTS.len() as i32 - 1;
                // Valeur hors crans : on part de la vraie valeur et on va au
                // premier cran au-delà (ou en deçà), pas un saut depuis un
                // cran qui n'était pas le vrai.
                let i = match self.fps_reel {
                    Some(reel) if sens > 0 => FPS_OPTS
                        .iter()
                        .position(|(_, x)| *x > reel)
                        .unwrap_or(max as usize),
                    Some(reel) => FPS_OPTS
                        .iter()
                        .rposition(|(_, x)| *x < reel && *x != 0)
                        .unwrap_or(0),
                    None => (self.fps_idx as i32 + sens).clamp(0, max) as usize,
                };
                if self.fps_reel.is_none() && i == self.fps_idx {
                    self.status = format!("FPS: {}", FPS_OPTS[i].0);
                    return;
                }
                self.fps_idx = i;
                self.fps_reel = None;
                let v = FPS_OPTS[i].1;
                self.status = run_script_args("MANGOHUD", &["set-fps", &v.to_string()]);
                println!("FPS_IDX {} ({})", i, v);
            }
            Entree::Mango => {
                let max = MH_OPTS.len() as i32 - 1;
                let i = (self.mh_idx as i32 + sens).clamp(0, max) as usize;
                if i == self.mh_idx {
                    self.status = format!("MANGOHUD: {}", MH_OPTS[i].0);
                    return;
                }
                self.mh_idx = i;
                let v = MH_OPTS[i].1;
                self.status = run_script_args("MANGOHUD", &["set-vue", v]);
                println!("MH_IDX {} ({})", i, v);
            }
            Entree::Duree => {
                let max = REPR_OPTS.len() as i32 - 1;
                let i = (self.repr_idx as i32 + sens).clamp(0, max) as usize;
                self.repr_idx = i;
                self.status = format!("DUREE REPLAY: {}s", REPR_OPTS[i].1);
                // la durée du buffer appartient au démon : même fichier
                self.cap.set("replay_sec", &REPR_OPTS[i].1.to_string());
                self.cap.ecrire();
                println!("REPR_IDX {} ({})", i, REPR_OPTS[i].1);
            }
            Entree::Codec => self.cap_cycle("codec", &capture::CODECS, sens),
            Entree::Qualite => self.cap_cycle("qualite", &capture::QUALITES, sens),
            Entree::ShotFormat => {
                self.cap_cycle("shot_format", &capture::SHOT_FORMATS, sens)
            }
            Entree::ShotQualite => {
                self.cap_cycle("shot_qualite", &capture::SHOT_QUALITES, sens)
            }
            Entree::Reso => self.cap_cycle("resolution", &capture::RESOS, sens),
            Entree::FpsRec => self.cap_cycle("fps", &capture::FPS, sens),
            Entree::Curseur => self.cap_cycle("curseur", &capture::CURSEURS, sens),
            Entree::AutoReplay => self.cap_bascule("auto_replay"),
            // réglé par A (interrupteur), pas par gauche/droite
            Entree::Style => self.basculer_style(),
            Entree::Booster => self.basculer_booster(),
            Entree::Action(_)
            | Entree::Appli(_)
            | Entree::Fenetre
            | Entree::Autre(_)
            | Entree::SousMenu(..)
            | Entree::ScanManettes
            | Entree::ManettesRecherche
            | Entree::ManettesMessage
            | Entree::Manette(_)
            | Entree::ManettesVide
            | Entree::ManetteTitre
            | Entree::ManettePrimaire
            | Entree::ManetteOublier
            | Entree::ScanReseau
            | Entree::ReseauMessage
            | Entree::Filaire(_)
            | Entree::Wifi(_)
            | Entree::ReseauVide
            | Entree::AudioSortie(_)
            | Entree::AudioEntree(_)
            | Entree::AudioAppli(_)
            | Entree::AudioMessage
            | Entree::AudioAppliTitre
            | Entree::AudioSection(_)
            | Entree::AudioVide(_) => {}
        }
    }

    /// Cycle une clé de `recorder.conf` : écrit le fichier et réveille le
    /// démon (il relit à chaud, aucun redémarrage).
    fn cap_cycle(&mut self, cle: &str, table: &[(&str, &str)], sens: i32) {
        let i = capture::idx(&self.cap, cle, table) as i32;
        let j = (i + sens).clamp(0, table.len() as i32 - 1) as usize;
        self.cap.set(cle, table[j].1);
        self.cap.ecrire();
        self.status = format!("{}: {}", cle.to_uppercase(), table[j].0);
        println!("CAP {}={}", cle, table[j].1);
    }

    fn cap_bascule(&mut self, cle: &str) {
        let v = if self.cap.get(cle) == Some("1") { "0" } else { "1" };
        self.cap.set(cle, v);
        self.cap.ecrire();
        self.status = format!("{}: {}", cle.to_uppercase(), if v == "1" { "OUI" } else { "NON" });
        println!("CAP {}={}", cle, v);
    }

    fn auto_replay(&self) -> bool {
        self.cap.get("auto_replay") == Some("1")
    }

    /// Ligne de réglage compacte : libellé à gauche, valeur à droite.
    /// Ligne de réglage « à crans » : titre, valeur courante à droite, et le
    /// slider gradué dessous — le langage de VOLUME / FPS / DURÉE REPLAY.
    /// Les énumérations de CAPTURE s'y alignent, sinon la section jure avec
    /// le reste du panneau.
    fn ligne_gradee(&self, cv: &mut Canvas, x: i32, pad: i32, inner: i32, y: i32,
                    titre: &str, color: u32, val: &str, nb: usize, idx: usize, sel: bool) {
        cv.text_fit(x + pad + 36, y, titre, 3, color, inner - 36);
        self.valeur_droite(cv, x + pad + inner, y, val, 2, color);
        self.curseur_ligne(cv, x + pad + 36, y + 40, inner - 36, nb, idx, sel);
    }

    /// Pixels disponibles pour la liste de la page courante.
    fn liste_budget(&self) -> i32 {
        let ph = self.hauteur_cadre();
        // mêmes repères que `draw()` : en console la liste commence à 62 px,
        // ailleurs à 180 px (+ logo) ; l'aide du bas commence à `ph - pied`.
        // Le budget s'arrête 8 px avant.
        let haut = if self.console {
            62
        } else {
            180 + self.decalage_logo()
        };
        let pied = if self.console { 74 } else { 114 };
        (ph - pied - 8 - haut).max(46)
    }

    /// Nom de plugin KWin unique pour un script jetable.
    fn nom_plugin(&mut self, base: &str) -> String {
        self.seq += 1;
        format!("gablue-{base}-{}-{}", self.inst, self.seq)
    }

    /// Remplit la page « fenêtres » depuis KWin (`lister.js` pousse une
    /// entrée par fenêtre puis `Fin`). L'attente est bornée : si KWin ne
    /// répond pas, on affiche une liste vide plutôt que de figer le panneau.
    /// Lit les fenêtres auprès de KWin, sans toucher à la page affichée : sert
    /// à la page « fenêtres » ET à l'activation d'une appli déjà ouverte.
    fn lire_fenetres(&mut self) -> Option<Vec<Fenetre>> {
        let plugin = self.nom_plugin("lister");
        let Some(kbus) = &self.kbus else {
            self.status = "FENETRES: KWIN INJOIGNABLE".to_string();
            return None;
        };
        let Some(chemin) = script_instance("lister.js", &self.bus) else {
            self.status = "FENETRES: SCRIPT ABSENT".to_string();
            return None;
        };
        // sentinelle : `fin` = usize::MAX tant que `Fin(n)` n'est pas arrivé
        if let Some(st) = &self.win_etat {
            if let Ok(mut p) = st.lock() {
                p.liste.clear();
                p.fin = usize::MAX;
            }
        }
        self.plugins.push(plugin.clone());
        if !kbus.lancer_nomme(&chemin, &plugin) {
            self.status = "FENETRES: ECHEC KWIN".to_string();
            return None;
        }
        let t0 = Instant::now();
        loop {
            let mut recu = false;
            if let Some(st) = &self.win_etat {
                if let Ok(p) = st.lock() {
                    recu = p.fin != usize::MAX;
                }
            }
            if recu || t0.elapsed() > Duration::from_millis(400) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // le script n'a plus rien à faire : la liste est arrivée (ou le délai
        // est écoulé) — on le décharge pour ne pas laisser de moteur JS vivre
        let _ = kbus.decharger(&plugin);
        let liste = match &self.win_etat {
            Some(st) => match st.lock() {
                Ok(p) => p.liste.clone(),
                Err(_) => Vec::new(),
            },
            None => Vec::new(),
        };
        Some(liste)
    }

    /// Page « fenêtres » : lit la liste, précharge les icônes et l'affiche.
    fn charger_fenetres(&mut self) {
        let Some(liste) = self.lire_fenetres() else {
            return;
        };
        self.fenetres = liste;
        // trous possibles (un appel D-Bus perdu) : on n'indexe que le valide
        self.fen_items = self
            .fenetres
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.class.is_empty())
            .map(|(i, _)| Entree::Autre(i))
            .collect();
        // icônes préchargées : rasteriser un SVG pendant le dessin ferait
        // sauter le panneau (une seule fois par icône, cache disque ensuite)
        let cles: Vec<String> = self
            .fenetres
            .iter()
            .map(|f| format!("{}|{}", f.desktop, f.class))
            .collect();
        for (cle, f) in cles.iter().zip(self.fenetres.iter()) {
            if !self.icones.contains_key(cle) {
                let ic = charger_icone(&f.desktop, &f.class, &f.caption);
                self.icones.insert(cle.clone(), ic);
            }
        }

        if self.page != Page::Fenetres {
            self.fen_retour = self.page;
        }
        self.page = Page::Fenetres;
        self.selected = 0;
        self.fen_top = 0;
        self.arme = None;
        let n = self.fen_items.len();
        eprintln!("DBG apres attente : liste={} items={}", self.fenetres.len(), n);
        self.status = if n == 0 {
            "AUCUNE FENETRE".to_string()
        } else {
            format!("{n} FENETRE(S) - A POUR ACTIVER")
        };
        println!("FENETRES n={n}");
    }

    /// Rend active la fenêtre `i` de la liste (script KWin jetable sur son UUID).
    fn activer_fenetre(&mut self, i: usize) {
        let Some(f) = self.fenetres.get(i).cloned() else {
            self.status = "ACTIVER: FENETRE INCONNUE".to_string();
            return;
        };
        let ok = self.activer_par_uuid(&f.uuid);
        // on revient d'où l'on vient : la liste est un aller-retour
        self.page = self.fen_retour;
        self.selected = self.premier_action();
        self.status = if ok {
            format!("ACTIVE: {}", f.titre())
        } else {
            "ACTIVER: ECHEC KWIN".to_string()
        };
        println!("ACTIVER uuid={} ok={ok}", f.uuid);
    }

    /// Rend active la fenêtre d'UUID `uuid` (script KWin jetable).
    fn activer_par_uuid(&mut self, uuid: &str) -> bool {
        if uuid.is_empty() {
            self.status = "ACTIVER: UUID INCONNU".to_string();
            return false;
        }
        let plugin = self.nom_plugin("activer");
        let Some(kbus) = &self.kbus else {
            self.status = "ACTIVER: KWIN INJOIGNABLE".to_string();
            return false;
        };
        // UUID entre guillemets : c'est une chaîne `{…}` côté KWin
        let script = format!(
            "var ws = workspace.stackingOrder;\n             for (var i = 0; i < ws.length; i++) {{\n             \x20   if (String(ws[i].internalId) === \"{}\") {{ workspace.activeWindow = ws[i]; break; }}\n             }}\n",
            uuid
        );
        let chemin = format!(
            "/tmp/opencode/kwin-activer-{}.js",
            std::process::id()
        );
        let chemin = chemin.as_str();
        if std::fs::write(chemin, script).is_err() {
            self.status = "ACTIVER: ECRITURE IMPOSSIBLE".to_string();
            return false;
        }
        kbus.un_shot(chemin, &plugin)
    }

    /// Fenêtre d'une appli du menu, si elle est déjà ouverte. Un appui sur une
    /// appli qui tourne doit l'amener au premier plan, jamais la relancer ni la
    /// fermer (l'ancienne bascule la tuait).
    fn fenetre_appli(&mut self, nom: &str) -> Option<Fenetre> {
        // Pas de test sur `motifs_appli` : Steam n'y figure pas, sa
        // comparaison exacte vit dans `appli_correspond`, et une appli
        // inconnue n'y correspond simplement à rien.
        let liste = self.lire_fenetres()?;
        liste
            .into_iter()
            .find(|f| appli_correspond(nom, &f.class, &f.desktop))
    }

    /// Le frontend tourne-t-il avec un **jeu affiché** ? Ni Steam ni ES-DE ne
    /// publient de `running.txt` (seuls les jeux déclarés le font) : on regarde
    /// les fenêtres — une fenêtre dont le PID descend de celle du frontend est
    /// le jeu qu'il a lancé (émulateur d'ES-DE, jeu Steam). Fermer le frontend
    /// tuerait ce jeu : l'appelant demande alors confirmation.
    fn frontend_joue(&mut self, nom: &str) -> bool {
        let Some(front) = self.fenetre_appli(nom) else {
            return false;
        };
        if front.pid <= 1 {
            return false;
        }
        let Some(liste) = self.lire_fenetres() else {
            return false;
        };
        let arbre = descendants(front.pid);
        liste
            .iter()
            .any(|w| w.pid > 1 && w.pid != front.pid && arbre.contains(&w.pid))
    }

    /// Fenêtre précédente/suivante (L2/R2), sans ouvrir la liste.
    fn cycler_fenetre(&mut self, sens: i32) {
        let plugin = self.nom_plugin("cycle");
        let Some(kbus) = &self.kbus else {
            self.status = "FENETRE: KWIN INJOIGNABLE".to_string();
            return;
        };
        // Script **généré** : l'ancre est l'UUID de la fenêtre active (que
        // l'overlay connaît par wininfo), pas `workspace.activeWindow` — le
        // panneau peut être la fenêtre active, et `indexOf` renvoyait alors -1,
        // d'où un L2 qui retombait toujours sur la même fenêtre (constaté).
        // L'ordre de parcours est **stable** (gauche→droite, puis haut→bas) :
        // `stackingOrder` change à chaque activation, la fenêtre activée
        // remonte, donc il ne peut pas servir de repère (L2 rebondissait sur
        // les deux dernières fenêtres).
        let script = CYCLE_JS
            .replace("__CIBLE__", &self.win.uuid)
            .replace("__SENS__", if sens < 0 { "-1" } else { "1" })
            .replace(
                "__MASQUER_LAUNCHER__",
                if self.masquer_launcher_au_cycle() { "true" } else { "false" },
            );
        let chemin = format!("/tmp/opencode/kwin-cycle-{}.js", std::process::id());
        let chemin = chemin.as_str();
        if std::fs::write(chemin, script).is_err() {
            self.status = "FENETRE: ECRITURE IMPOSSIBLE".to_string();
            return;
        }
        let ok = kbus.un_shot(chemin, &plugin);
        self.status = if ok {
            if sens < 0 {
                "FENETRE: PRECEDENTE".to_string()
            } else {
                "FENETRE: SUIVANTE".to_string()
            }
        } else {
            "FENETRE: ECHEC KWIN".to_string()
        };
        println!("CYCLE {sens} ok={ok}");
    }

    /// Bascule le plein écran de la fenêtre active (script KWin jetable).
    fn basculer_plein_ecran(&mut self) {
        let plugin = self.nom_plugin("fs");
        let Some(kbus) = &self.kbus else {
            self.status = "PLEIN ECRAN: KWIN INJOIGNABLE".to_string();
            return;
        };
        let Some(chemin) = chemin_kwin("fullscreen.js") else {
            self.status = "PLEIN ECRAN: SCRIPT ABSENT".to_string();
            return;
        };
        let ok = kbus.un_shot(&chemin, &plugin);
        self.status = if ok {
            format!("PLEIN ECRAN: {}", if self.win.fullscreen { "SORTIE" } else { "ACTIVE" })
        } else {
            "PLEIN ECRAN: ECHEC".to_string()
        };
        println!("FULLSCREEN {ok}");
    }

    /// Ferme la fenêtre active : SIGKILL sur le processus **et ses descendants**.
    /// Un `kill` du seul PID de la fenêtre laissait les enfants vivants :
    /// émulateur lancé par ES-DE (enfant du frontend), sous-processus d'une
    /// AppImage, WebEngine d'une appli flatpak — reparentés à systemd, ils
    /// continuent de tourner sans fenêtre.
    ///
    /// Rend `true` si le kill a été envoyé : l'appelant retire alors le
    /// panneau, sa cible n'existant plus (demandé le 01/12/2026).
    fn fermer_fenetre(&mut self) -> bool {
        self.arme = None;
        let pid = self.win.pid;
        self.tuer_arbre_pid(pid)
    }

    /// Tue un PID **et tous ses descendants** (SIGKILL, enfants d'abord) — le
    /// geste de `FERMER` / `FERMER L'APPLICATION`.
    fn tuer_arbre_pid(&mut self, pid: i32) -> bool {
        if pid <= 1 {
            self.status = "FERMER: PID INCONNU".to_string();
            return false;
        }
        let enfants = descendants(pid);
        // Enfants d'abord : tuer le parent en premier les orphelinerait
        // (reparentés à systemd) avant qu'on ait pu les atteindre.
        let mut tues = 0;
        for p in enfants.iter().rev() {
            if unsafe { libc::kill(*p, libc::SIGKILL) } == 0 {
                tues += 1;
            }
        }
        let rc = unsafe { libc::kill(pid, libc::SIGKILL) };
        if rc == 0 {
            // Débogueur d'un plantage précédent, reparenté à systemd : il
            // garderait le wineserver vivant, donc la session « maître ».
            tuer_winedbg_orphelins();
        }
        self.status = if rc == 0 {
            if tues > 0 {
                format!("FERMEE: PID {pid} +{tues} ENFANT(S)")
            } else {
                format!("FERMEE: PID {pid}")
            }
        } else {
            format!("FERMER: ECHEC ({})", std::io::Error::last_os_error())
        };
        println!("KILL {pid} enfants={tues} rc={rc}");
        rc == 0
    }

    /// Ferme l'application compagne ouverte **derrière le jeu** (YOUTUBE,
    /// GABLUE TV, JELLYFIN) sans toucher à la partie : même mise à mort que
    /// `FERMER L'APPLICATION` (arbre du PID de sa fenêtre).
    fn fermer_appli_compagne(&mut self) -> bool {
        self.arme = None;
        let Some(app) = self.bascule_app.clone() else {
            self.status = "FERMER: AUCUNE APPLICATION".to_string();
            return false;
        };
        let nom = nom_compagne_fenetre(&app.class, &app.desktop, &app.caption)
            .unwrap_or("APPLICATION");
        let ok = self.tuer_arbre_pid(app.pid);
        if ok {
            self.status = format!("{nom}: FERMEE");
        }
        println!("FERMER APPLI {nom} pid={} ok={ok}", app.pid);
        ok
    }

    /// Force la fin du jeu **publié** quand sa fenêtre n'est plus là, sans
    /// `killthemall` (qui tuerait tous les jeux Windows et émulateurs de
    /// l'utilisateur, alors qu'un seul est visé). Trois cas, selon ce que le
    /// `running.txt` publie :
    ///
    /// - `gwine` : SIGTERM au lanceur — son trap tue l'arbre Wine, les
    ///   processus reparentés à systemd (par `WINEPREFIX`) et démonte le
    ///   `.wgp`. Tuer son `bwrap` nous-mêmes laisserait les enfants vivants ;
    /// - `lgplaunch` : ses enfants (le jeu) sont tués, il poursuit sa sortie
    ///   et démonte le `.lgp` (aucun trap TERM côté bash) ;
    /// - sans lanceur dans la liste (`glauncher` ne publie que le jeu) :
    ///   arbre de chaque PID publié, comme la fermeture d'une fenêtre.
    ///
    /// Rend `true` si au moins un signal est parti : l'appelant referme alors
    /// le panneau, sa cible n'existant plus.
    fn forcer_fermeture(&mut self) -> bool {
        let jeux = lire_jeux_actifs();
        if jeux.is_empty() {
            self.status = "FORCER: AUCUN JEU".to_string();
            return false;
        }
        let mut faits = 0;
        for jeu in &jeux {
            faits += arreter_jeu(jeu).0;
        }
        self.status = if faits > 0 {
            format!("FORCER: {faits} PROCESSUS")
        } else {
            "FORCER: ECHEC".to_string()
        };
        println!("FORCE FERMETURE: {faits} processus");
        faits > 0
    }

    /// `RELANCER LE JEU` : utilise l'action fermer le jeu puis relance la même
    /// partie (même paquet via `glauncher --launch`, ou même commande), sans
    /// attendre la sortie du panneau. La relance attend la mort des processus
    /// de l'ancienne partie (démontage du paquet) dans un script détaché.
    fn relancer_jeu(&mut self) -> bool {
        let jeux = lire_jeux_actifs();
        if jeux.is_empty() {
            self.status = "RELANCER: AUCUN JEU".to_string();
            return false;
        }
        // le jeu de la fenêtre active (ou le premier publié) ; ses deux
        // publications éventuelles (glauncher et gwine/lgplaunch) sont réunies
        let cible = self
            .jeu
            .as_ref()
            .and_then(|actif| jeux.iter().find(|jeu| meme_jeu(jeu, actif)).cloned())
            .unwrap_or_else(|| jeux[0].clone());
        let glauncher = std::env::var("GPAD_GLAUNCHER")
            .ok()
            .or_else(|| {
                let defaut = "/usr/bin/glauncher";
                std::path::Path::new(defaut)
                    .is_file()
                    .then(|| defaut.to_string())
            });
        let commande = jeux
            .iter()
            .filter(|jeu| meme_jeu(jeu, &cible))
            .find_map(|jeu| commande_relance_pour(jeu, glauncher.as_deref()))
            .or_else(|| commande_relance_pour(&cible, glauncher.as_deref()));
        let Some(commande) = commande else {
            self.status = "RELANCER: COMMANDE INCONNUE".to_string();
            println!("RELANCER: commande inconnue");
            return false;
        };
        // fermer d'abord (comme FERMER LE JEU), puis relancer une fois les
        // processus partis — seulement les publications de CE jeu : au bureau
        // `RELANCER LE JEU` vise l'app courante, pas un autre jeu publié
        let mut faits = 0;
        let mut attendre = Vec::new();
        for jeu in jeux.iter().filter(|jeu| meme_jeu(jeu, &cible)) {
            let (n, pids) = arreter_jeu(jeu);
            faits += n;
            attendre.extend(pids);
        }
        attendre.sort_unstable();
        attendre.dedup();
        if faits == 0 {
            self.status = "RELANCER: ECHEC".to_string();
            println!("RELANCER: echec de la fermeture");
            return false;
        }
        match lancer_relance(&attendre, &commande) {
            Ok(()) => {
                self.status = "RELANCER: EN COURS".to_string();
                println!(
                    "RELANCER pid={:?} cmd={} {}",
                    attendre,
                    commande.programme,
                    commande.args.join(" ")
                );
                true
            }
            Err(e) => {
                self.status = format!("RELANCER: ECHEC ({e})");
                println!("RELANCER: echec {e}");
                false
            }
        }
    }

    /// Volume du sink par défaut, appliqué en direct (5 % par cran).
    fn set_vol(&mut self, v: i32) {
        self.vol = v.clamp(0, 100);
        let _ = std::process::Command::new("/usr/bin/pactl")
            .args([
                "set-sink-volume",
                "@DEFAULT_SINK@",
                &format!("{}%", self.vol),
            ])
            .status();
        self.status = format!("VOLUME {}%", self.vol);
        println!("VOLUME {}", self.vol);
    }

    /// État « muet » du sink par défaut. `LC_ALL=C` : sinon la sortie est
    /// traduite (« Mute: non ») et un test sur « yes » rate en silence.
    fn lire_mute() -> bool {
        std::process::Command::new("/usr/bin/pactl")
            .args(["get-sink-mute", "@DEFAULT_SINK@"])
            .env("LC_ALL", "C")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("yes"))
            .unwrap_or(false)
    }

    /// A sur la ligne VOLUME : muet / non muet (le niveau est conservé).
    fn toggle_mute(&mut self) {
        let _ = std::process::Command::new("/usr/bin/pactl")
            .args(["set-sink-mute", "@DEFAULT_SINK@", "toggle"])
            .env("LC_ALL", "C")
            .status();
        self.vol_mute = Self::lire_mute();
        self.status = if self.vol_mute {
            "VOLUME: MUET".to_string()
        } else {
            format!("VOLUME {}%", self.vol)
        };
        println!("MUTE {}", self.vol_mute);
    }

    /// Règle le volume d'un flux (jeu ou app compagne). On relit ensuite la
    /// valeur réelle : `pactl` peut borner ou refuser, l'écran ne doit pas
    /// afficher un chiffre inventé.
    fn regler_flux(&mut self, cible: Cible, delta: i32) {
        let flux = match cible {
            Cible::Jeu => self.son_jeu.clone(),
            Cible::App => self.son_app.clone(),
        };
        let Some(flux) = flux else {
            self.status = "CE FLUX N'EXISTE PLUS".to_string();
            self.refresh_sons();
            return;
        };
        let cible_pct = (flux.pourcent as i32 + delta).clamp(0, 100) as u8;
        if audio::regler(flux.index, cible_pct) {
            self.refresh_sons();
            self.status = format!(
                "{}: {}%",
                match cible {
                    Cible::Jeu => "VOLUME JEU",
                    Cible::App => "VOLUME APP",
                },
                cible_pct
            );
            println!("VOLUME FLUX {} {}%", flux.index, cible_pct);
        } else {
            self.status = "VOLUME: ECHEC".to_string();
        }
    }

    /// A sur une ligne de flux : muet / non muet, sans toucher aux autres.
    fn muter_flux(&mut self, cible: Cible) {
        let flux = match cible {
            Cible::Jeu => self.son_jeu.clone(),
            Cible::App => self.son_app.clone(),
        };
        let Some(flux) = flux else {
            self.status = "CE FLUX N'EXISTE PLUS".to_string();
            self.refresh_sons();
            return;
        };
        if audio::basculer_mute(flux.index) {
            self.refresh_sons();
            self.status = "MUET BASCULE".to_string();
        } else {
            self.status = "MUET: ECHEC".to_string();
        }
    }

    fn refresh_volume(&mut self) {
        self.vol_mute = Self::lire_mute();
        if let Ok(o) = std::process::Command::new("/usr/bin/pactl")
            .args(["get-sink-volume", "@DEFAULT_SINK@"])
            .env("LC_ALL", "C")
            .output()
        {
            let t = String::from_utf8_lossy(&o.stdout);
            if let Some(p) = t.split('%').next().and_then(|h| h.rsplit(' ').next()) {
                if let Ok(v) = p.trim().parse::<i32>() {
                    self.vol = v.clamp(0, 100);
                }
            }
        }
    }

    /// Deux styles (RETRO / MODERNE) : un appui bascule, la ligne s'appelle
    /// « Style retro » / « Style moderne » et l'interrupteur dit lequel.
    fn basculer_style(&mut self) {
        let i = 1 - self.style_idx.min(1);
        self.style_idx = i;
        self.th = theme_pour(i);
        // MODERNE : la police n'est chargée qu'une fois
        self.police = if i == 1 {
            self.police.take().or_else(charger_police)
        } else {
            None
        };
        ecrire_style(STYLE_KEYS[i]);
        self.status = format!("STYLE: {}", STYLE_OPTS[i]);
        println!(
            "STYLE {} ({}) police={}",
            STYLE_OPTS[i],
            STYLE_KEYS[i],
            if self.police.is_some() { "ttf" } else { "bitmap" }
        );
    }

    /// Lit l'état du VRR (`vrr.sh get` : `vrr=auto|never|mixte|indispo`).
    /// `mixte` (une sortie en auto, une en never) compte comme actif : la ligne
    /// dit « quelque chose est synchronisé », et un appui repasse tout en auto.
    fn refresh_vrr(&mut self) {
        if let Ok(p) = std::env::var("VRR") {
            if let Ok(o) = std::process::Command::new(&p).arg("get").output() {
                let t = String::from_utf8_lossy(&o.stdout);
                self.vrr_on = matches!(t.trim(), "vrr=auto" | "vrr=mixte");
            }
        }
    }

    /// Lit l'état du booster « premier plan » (`booster.sh get` :
    /// `booster=on|off`). La clé absente de `kcgroupsrc` vaut **on** (défaut de
    /// Plasma, et c'est ainsi que Gablue Manager la lit).
    fn refresh_booster(&mut self) {
        if let Ok(p) = std::env::var("BOOSTER") {
            if let Ok(o) = std::process::Command::new(&p).arg("get").output() {
                let t = String::from_utf8_lossy(&o.stdout);
                self.booster_on = t.trim() == "booster=on";
            }
        }
    }

    /// Bascule le booster. Pas de relecture en boucle : le script écrit la clé
    /// et relance/arrête le service utilisateur, on relit son verdict.
    fn basculer_booster(&mut self) {
        self.status = run_script_args("BOOSTER", &["toggle"]);
        self.refresh_booster();
        println!(
            "BOOSTER {}",
            if self.booster_on { "actif" } else { "inactif" }
        );
    }

    /// Lit les réglages MangoHud pour positionner les vues sur l'état réel.
    fn refresh_mangohud(&mut self) {
        if let Ok(p) = std::env::var("MANGOHUD") {
            if let Ok(o) = std::process::Command::new(&p).arg("get").output() {
                let t = String::from_utf8_lossy(&o.stdout);
                for l in t.lines() {
                    if let Some(v) = l.strip_prefix("fps=") {
                        if let Ok(f) = v.trim().parse::<i32>() {
                            // Hors crans (MangoJuice, dialogue « MangoHud… » de
                            // Gablue Manager) : la valeur est gardée pour
                            // l'affichage et le curseur se pose sur le cran le
                            // plus proche — muet, il annonçait « 60 » pour un
                            // fichier à 144.
                            self.fps_reel = if FPS_OPTS.iter().any(|(_, x)| *x == f) {
                                None
                            } else {
                                Some(f)
                            };
                            self.fps_idx = FPS_OPTS
                                .iter()
                                .position(|(_, x)| *x == f)
                                .unwrap_or_else(|| {
                                    FPS_OPTS
                                        .iter()
                                        .enumerate()
                                        .min_by_key(|(_, (_, x))| (x - f).abs())
                                        .map(|(i, _)| i)
                                        .unwrap_or(0)
                                });
                        }
                    }
                    if let Some(v) = l.strip_prefix("vue=") {
                        if let Some(i) = MH_OPTS.iter().position(|(_, x)| *x == v.trim()) {
                            self.mh_idx = i;
                        }
                    }
                }
            }
        }
    }

    fn apply_menu(&mut self, a: Action) {
        // Scan manuel en cours : le menu reste bloqué ouvert. Aucune sortie
        // (B/Échap, changement de page, cycle de fenêtres) tant que le scan
        // tourne ; seule l'action ARRETER LE SCAN ou la connexion libère.
        if self.scan_actif {
            match a {
                Action::Cancel | Action::Page(_) | Action::Cycle(_) => {
                    println!("SCAN: sortie ignoree ({a:?})");
                    return;
                }
                _ => {}
            }
        }
        // Sur une ligne de réglage, gauche/droite règle immédiatement ;
        // haut/bas continuent de naviguer : on se pose, on règle, on repart.
        // page vide (aucune fenêtre listée) : pas d'entrée à régler
        if self
            .liste()
            .get(self.selected)
            .map(|e| e.reglage())
            .unwrap_or(false)
        {
            match a {
                Action::Left => {
                    self.regler(-1);
                    self.ajuster_defilement();
                    return;
                }
                Action::Right => {
                    self.regler(1);
                    self.ajuster_defilement();
                    return;
                }
                _ => {}
            }
        }
        match a {
            Action::Page(sens) => {
                // R1 avance, L1 recule (les deux allaient dans le même sens) ;
                // une catégorie et la liste des fenêtres sont des allers-retours :
                // L1/R1 en sortent, vers la page de premier niveau
                let base = match self.page {
                    Page::Fenetres | Page::Fenetre => self.fen_retour,
                    Page::Categorie(_)
                    | Page::Manettes
                    | Page::Manette
                    | Page::Reseau
                    | Page::Audio
                    | Page::AudioAppli => Page::Accueil,
                    p => p,
                };
                let i = ORDRE_PAGES.iter().position(|p| *p == base).unwrap_or(0) as i32;
                let j = (i + sens).rem_euclid(ORDRE_PAGES.len() as i32) as usize;
                self.aller_page(ORDRE_PAGES[j], sens);
            }
            Action::Up => {
                self.selected = self.pas_selectable(self.selected, -1);
                self.ajuster_defilement();
                println!("NAV UP {}", self.selected);
            }
            Action::Down => {
                self.selected = self.pas_selectable(self.selected, 1);
                self.ajuster_defilement();
                println!("NAV DOWN {}", self.selected);
            }
            Action::Left | Action::Right => {
                self.status = format!("{a:?} SANS EFFET");
                println!("NAV {a:?}");
            }
            // L2/R2 : panneau ouvert et application compagne présente → on
            // bascule jeu ⇄ app (le geste du quotidien : regarder une vidéo à
            // côté du jeu). Sinon, défilement des fenêtres comme avant.
            Action::Cycle(sens) => {
                if self.visible && !self.closing {
                    // les fenêtres ont pu changer depuis l'ouverture du panneau
                    self.refresh_bascule();
                }
                if self.visible && !self.closing && self.bascule_app.is_some() {
                    self.basculer();
                } else {
                    self.cycler_fenetre(sens);
                }
            }
            Action::Accept => self.run_item(),
            // Une confirmation est en attente : B ne fait QUE la désarmer.
            // Il ne doit ni revenir en arrière ni fermer le panneau (demandé) —
            // c'est le geste « annuler » de la ligne rouge.
            Action::Cancel if self.arme.is_some() => {
                if let Some(nom) = self.arme.take() {
                    println!("DESARME ({nom}) par B");
                }
                self.status = "PRET".to_string();
            }
            Action::Cancel if self.page == Page::Fenetre => {
                // on revient d'où l'on vient, **le curseur sur le nom de la
                // fenêtre** : c'est de là qu'on a ouvert la page, on doit
                // pouvoir relancer/repartir de là (demandé à l'usage)
                self.page = self.fen_page_retour;
                let sel = self
                    .index_entete()
                    .unwrap_or_else(|| self.premier_action());
                self.selected = sel;
                self.arme = None;
                self.status = "RETOUR".to_string();
                println!("FENETRE retour {:?} sel={sel}", self.page);
            }
            Action::Cancel if self.page == Page::Fenetres => {
                // la liste est un aller-retour : B revient sur la page qui l'a
                // ouverte au lieu de fermer tout le panneau (constaté : on
                // quittait le menu pour un simple retour en arrière)
                self.page = self.fen_retour;
                self.selected = self.premier_action();
                self.fen_top = 0;
                self.arme = None;
                self.status = "RETOUR".to_string();
                println!("FENETRES retour {:?}", self.page);
            }
            Action::Cancel if self.page == Page::AudioAppli => {
                self.retour_audio();
            }
            Action::Cancel if self.page == Page::Audio => {
                self.arreter_audio();
                self.audio_items.clear();
                self.page = Page::Accueil;
                self.pdep = None;
                self.reg_top = 0;
                self.arme = None;
                self.selected = self
                    .accueil
                    .iter()
                    .position(|e| *e == Entree::Action("OPTIONS AUDIO"))
                    .unwrap_or(0);
                self.status = if self.console {
                    "MENU SYSTEME".to_string()
                } else {
                    "MENU: CATEGORIES".to_string()
                };
                println!("AUDIO retour");
            }
            Action::Cancel if self.page == Page::Reseau => {
                self.arreter_reseau();
                self.page = Page::Accueil;
                self.pdep = None;
                self.reg_top = 0;
                self.arme = None;
                self.selected = self
                    .accueil
                    .iter()
                    .position(|e| *e == Entree::Action("OPTIONS RESEAU"))
                    .unwrap_or(0);
                self.status = if self.console {
                    "MENU SYSTEME".to_string()
                } else {
                    "MENU: CATEGORIES".to_string()
                };
                println!("RESEAU retour");
            }
            Action::Cancel if self.page == Page::Manette => {
                self.retour_manettes();
            }
            Action::Cancel if self.page == Page::Manettes => {
                // retour d'où la page a été ouverte (accueil ou menu système),
                // curseur sur l'entrée qui l'a ouverte ; scan/action coupés
                self.arreter_manettes();
                self.manettes_mac = None;
                self.page = Page::Accueil;
                self.pdep = None;
                self.reg_top = 0;
                self.arme = None;
                self.selected = self
                    .accueil
                    .iter()
                    .position(|e| *e == Entree::Action("MANETTES BLUETOOTH"))
                    .unwrap_or(0);
                self.status = if self.console {
                    "MENU SYSTEME".to_string()
                } else {
                    "MENU: CATEGORIES".to_string()
                };
                println!("MANETTES retour");
            }
            Action::Cancel if self.est_categorie() => {
                // B dans une catégorie : retour à l'accueil, **curseur sur la
                // catégorie** d'où l'on vient (on enchaîne sur la voisine)
                let cat = match self.page {
                    Page::Categorie(cat) => cat,
                    _ => unreachable!(),
                };
                self.page = Page::Accueil;
                self.selected = self
                    .accueil
                    .iter()
                    .position(|e| matches!(e, Entree::SousMenu(_, c) if *c == cat))
                    .unwrap_or(0);
                self.reg_top = 0;
                self.arme = None;
                self.status = "RETOUR".to_string();
                println!("CATEGORIE retour {:?}", cat);
            }
            Action::Cancel => {
                self.status = "FERMETURE".to_string();
                println!("CLOSE (manette)");
                self.request_close();
            }
        }
    }

    /// Glyphe embarqué de la famille du pad connecté (`None` tant que le
    /// style MODERNE n'a pas chargé ses images).
    fn glyphe(&self, nom: &str) -> Option<&Icone> {
        self.glyphes
            .iter()
            .find(|(n, _)| *n == nom)
            .map(|(_, ic)| ic)
    }

    /// Largeur qu'occuperait une suite d'items d'aide, sans rien dessiner.
    fn aide_largeur(&self, cv: &Canvas, items: &[(&str, &str)]) -> i32 {
        let mut w = 0;
        for (g, label) in items {
            // `l1|r1` = deux glyphes accolés (paire de gâchettes)
            for nom in g.split('|') {
                if self.glyphe(nom).is_some() {
                    w += TAILLE_GLYPHE + 3;
                }
            }
            if !label.is_empty() {
                w += 2 + cv.largeur(label, 2);
            }
            w += 16;
        }
        (w - 16).max(0)
    }

    /// Ligne d'aide « glyphe + libellé », dans la police active. Retourne la
    /// largeur consommée.
    fn aide_ligne(
        &self,
        cv: &mut Canvas,
        x: i32,
        y: i32,
        items: &[(&str, &str)],
        color: u32,
    ) -> i32 {
        let mut cx = x;
        for (g, label) in items {
            for nom in g.split('|') {
                if let Some(ic) = self.glyphe(nom) {
                    // glyphe dans SES couleurs (vert A, rouge B, bleu X…) :
                    // teinté d'une seule couleur, la lettre évidée du disque
                    // disparaît à cette taille (constaté, illisible)
                    cv.icone(cx, y - 7, TAILLE_GLYPHE, ic);
                    cx += TAILLE_GLYPHE + 3;
                }
            }
            if label.is_empty() {
                cx += 13; // sépare deux groupes de glyphes
                continue;
            }
            cx += 2;
            cv.text(cx, y, label, 2, color);
            cx += cv.largeur(label, 2) + 16;
        }
        cx - x
    }

    /// Change de page en lançant le glissement horizontal du **contenu**
    /// (l'en-tête de fenêtre reste en place, comme demandé).
    fn aller_page(&mut self, p: Page, sens: i32) {
        let ancienne = self.page;
        if p == ancienne {
            return;
        }
        self.quitter_manettes_si_besoin(ancienne, p);
        self.quitter_reseau_si_besoin(ancienne, p);
        self.quitter_audio_si_besoin(ancienne, p);
        self.pdep = Some((ancienne, p, Instant::now(), sens));
        self.page = p;
        self.selected = if p == Page::Fenetres {
            0
        } else {
            self.premier_action()
        };
        self.fen_top = 0;
        self.arme = None;
        self.status = match p {
            Page::Accueil => "MENU: CATEGORIES".to_string(),
            Page::Categorie(cat) => format!("MENU: {}", cat.nom()),
            Page::Applis => "MENU: APPLICATIONS".to_string(),
            Page::Fenetre => "MENU: FENETRE".to_string(),
            Page::Fenetres => "MENU: FENETRES".to_string(),
            Page::Manettes => "MANETTES".to_string(),
            Page::Manette => "MANETTE".to_string(),
            Page::Reseau => "OPTIONS RESEAU".to_string(),
            Page::Audio => "OPTIONS AUDIO".to_string(),
            Page::AudioAppli => "SORTIE APPLICATION".to_string(),
        };
        println!("PAGE {:?} sens={sens}", p);
    }

    /// Ouvre une catégorie. Son contenu est figé à l'entrée (reconstruit par
    /// `maj_accueil` s'il change), le curseur va sur la première action.
    ///
    /// **Pas de glissement** : l'animation de `aller_page` rejoue l'ancienne
    /// liste en changeant `page`, or toutes les catégories partagent le même
    /// `cat_items` — l'ancienne serait dessinée avec le contenu de la
    /// nouvelle (deux menus mélangés).
    fn entrer_categorie(&mut self, cat: Cat) {
        let items = cat.entrees(self.dispo());
        self.cat_items = items;
        self.page = Page::Categorie(cat);
        self.pdep = None;
        self.reg_top = 0;
        self.selected = self.premier_action();
        self.arme = None;
        self.status = format!("MENU: {}", cat.nom());
        println!("PAGE {:?}", cat);
    }

    fn est_categorie(&self) -> bool {
        matches!(self.page, Page::Categorie(_))
    }

    /// Ce qui existe maintenant : pilote les lignes conditionnelles.
    fn dispo(&self) -> Dispo {
        Dispo {
            replay: self.replay_active,
            jeu: self.son_jeu.is_some(),
            app: self.son_app.is_some(),
            bascule: self.bascule_app.is_some(),
            fenetre_jeu: self.jeu.is_some(),
            jeu_publie: self.jeu_publie,
            fenetre_lanceur: fenetre_lanceur(&self.win.class, &self.win.desktop),
            app_active: nom_compagne_fenetre(
                &self.win.class,
                &self.win.desktop,
                &self.win.caption,
            ),
            app_compagne: self.bascule_app.as_ref().and_then(|f| {
                nom_compagne_fenetre(&f.class, &f.desktop, &f.caption)
            }),
            console: self.session_console,
        }
    }

    /// La page APPLIS propose les **lanceurs de jeux** (GLAUNCHER, ES-DE)
    /// **seulement quand aucun jeu ne tourne**.
    ///
    /// Pendant une partie, ouvrir la bibliothèque ou ES-DE par-dessus le jeu
    /// plein écran laissait un écran noir / interrompait la partie (signalé
    /// le 29/11/2026) : les lignes disparaissent, et l'appui est refusé même
    /// si la ligne était encore affichée (le temps d'une passe).
    fn maj_applis(&mut self) {
        let jeu = !lire_jeux_actifs().is_empty();
        if !applis_selon_jeu(&mut self.applis, jeu) {
            return;
        }
        if self.page == Page::Applis {
            self.selected = self.selected.min(self.applis.len().saturating_sub(1));
            self.dirty = true;
        }
        println!(
            "APPLIS {}",
            if jeu {
                "sans les lanceurs de jeux (partie en cours)"
            } else {
                "avec les lanceurs de jeux"
            }
        );
    }

    /// Relit les flux audio : celui du jeu (rattaché par les **quatre liens**
    /// de `jeu_de`, pas le seul arbre des PID du lanceur) et celui d'une
    /// application compagne (vidéo lancée à côté). Un flux n'existe que
    /// pendant la lecture : une app ouverte mais muette n'en a pas, et sa
    /// ligne n'est alors pas proposée.
    /// Relit les fenêtres pour le sélecteur jeu ⇄ application compagne : celle
    /// du jeu (mêmes liens) et celle de l'app (nom reconnu par
    /// `audio::est_compagne`). Un flux audio n'est pas nécessaire — une app
    /// ouverte mais muette a aussi une fenêtre, et on peut vouloir y
    /// retourner.
    fn refresh_bascule(&mut self) {
        // lignes de l'accueil qui dépendent de ces deux fenêtres : si l'une
        // apparaît ou disparaît panneau ouvert, la liste doit suivre (le
        // sélecteur n'existe que tant que l'app tourne, 01/12/2026)
        let avant = (
            self.bascule_jeu.is_some(),
            self.bascule_app.is_some(),
            self.bascule_launcher.is_some(),
            self.bascule_app.as_ref().and_then(|f| {
                nom_compagne_fenetre(&f.class, &f.desktop, &f.caption)
            }),
        );
        self.bascule_app = None;
        self.bascule_jeu = None;
        self.bascule_launcher = None;
        self.bascule_sur_app = false;
        // crochet de banc : deux fenêtres factices, pour photographier la
        // ligne sans jeu ni application ouverte. `sansjeu` : app compagne
        // devant + glauncher (le banc photographie `BASCULER SUR GLAUNCHER`,
        // 06/12/2026).
        if std::env::var_os("GPAD_BASCULE_DEMO").is_some() {
            let fenetre = |nom: &str, classe: &str, pid: i32, uuid: &str, active: bool| Fenetre {
                caption: nom.to_string(),
                class: classe.to_string(),
                desktop: classe.to_string(),
                pid,
                uuid: uuid.to_string(),
                active,
            };
            if std::env::var("GPAD_BASCULE_DEMO").as_deref() == Ok("sansjeu") {
                self.bascule_app = Some(fenetre(
                    "VacuumTube",
                    "rocks.shy.VacuumTube",
                    4242,
                    "{app}",
                    true,
                ));
                self.bascule_launcher = Some(fenetre(
                    "glauncher",
                    "glauncher",
                    4244,
                    "{launcher}",
                    false,
                ));
                self.bascule_sur_app = true;
            } else {
                self.bascule_app = Some(fenetre(
                    "VacuumTube",
                    "rocks.shy.VacuumTube",
                    4242,
                    "{app}",
                    false,
                ));
                self.bascule_jeu = Some(fenetre("Super Game", "gwine", 4243, "{jeu}", true));
            }
            return;
        }
        let Some(liste) = self.lire_fenetres() else {
            return;
        };
        let compagne = |f: &Fenetre| {
            audio::est_compagne(&f.class)
                || audio::est_compagne(&f.desktop)
                || audio::est_compagne(&f.caption)
        };
        self.bascule_app = liste.iter().find(|f| compagne(f)).cloned();
        // glauncher : sans jeu, c'est la cible du retour depuis l'app compagne
        // (le combo hors panneau le cherchait déjà à chaque appui ; le panneau
        // ne l'avait pas, donc `BASCULER` réactivait l'app déjà devant —
        // signalé le 06/12/2026). Même motif que le combo : la classe seule.
        self.bascule_launcher = liste.iter().find(|f| f.class == "glauncher").cloned();
        // Tous les jeux publiés, pas seulement celui de la fenêtre active :
        // une app compagne au premier plan fait `jeu_actif()` = None, et la
        // bascule retombait alors sur le cyclage des fenêtres au lieu de
        // reconnaître le jeu qui tourne derrière (constaté le 23/11/2026).
        // Le lien est celui de `jeu_de` (quatre liens), pas l'arbre des PID :
        // Wine reparente ses processus à systemd, la fenêtre du jeu n'est
        // alors ni publiée ni descendante (vécu gen1 29/11/2026, DQ7 via
        // gwine : `BASCULE jeu=None` malgré `WIN pid=6576`). Le lien par
        // **session** est coupé (liste de fenêtres : en console, glauncher et
        // le jeu partagent la session, glauncher passerait pour le jeu).
        let jeux = lire_jeux_actifs();
        self.bascule_jeu = liste
            .iter()
            .find(|f| f.pid > 0 && jeu_de_liens(&jeux, f.pid, false).is_some())
            .cloned();
        self.bascule_sur_app = liste
            .iter()
            .find(|f| f.active)
            .is_some_and(|f| compagne(f));
        // L'app compagne a disparu alors que le jeu était en sourdine : le son
        // est rendu sans attendre un geste — le sélecteur n'existe que tant
        // qu'une app est ouverte, et le jeu restait muet (demandé le 29/11/2026
        // avec l'ouverture d'une app depuis la page APPLIS).
        if self.jeu_muet && self.bascule_app.is_none() {
            let muets = self.muter_jeu(false);
            self.jeu_muet = false;
            self.dirty = true;
            println!("BASCULE app fermee -> son du jeu rendu ({muets} flux)");
        }
        println!(
            "BASCULE app={:?} jeu={:?} launcher={:?} sur_app={}",
            self.bascule_app.as_ref().map(|f| f.titre().to_string()),
            self.bascule_jeu.as_ref().map(|f| f.titre().to_string()),
            self.bascule_launcher.as_ref().map(|f| f.titre().to_string()),
            self.bascule_sur_app
        );
        if avant
            != (
                self.bascule_jeu.is_some(),
                self.bascule_app.is_some(),
                self.bascule_launcher.is_some(),
                self.bascule_app.as_ref().and_then(|f| {
                    nom_compagne_fenetre(&f.class, &f.desktop, &f.caption)
                }),
            )
        {
            // une app ouverte/fermée change la tête de l'accueil (et son
            // libellé) : reconstruire, comme les volumes et le replay
            self.maj_accueil();
            self.dirty = true;
        }
    }

    /// Passe du jeu à l'application compagne, ou l'inverse — **sans refermer
    /// le panneau** (29/11/2026). Sans jeu, bascule entre l'application
    /// compagne et **glauncher** : app devant → retour à la bibliothèque,
    /// bibliothèque devant → l'app.
    ///
    /// Activer la fenêtre ne suffit PAS : celle du jeu est **plein écran**, et
    /// KWin la garde dans une couche au-dessus des fenêtres normales — l'app
    /// activée restait derrière et l'écran semblait revenir au jeu (constaté
    /// le 23/11/2026 avec Gablue TV et Jellyfin). Le plein écran du jeu est
    /// donc retiré en allant vers l'app et remis en revenant ; l'activation
    /// part dans le MÊME script, sinon deux chargements KWin se marchent
    /// dessus. `keepAbove` est levé au passage : le launcher s'en sert le temps
    /// du démarrage du jeu, jamais après.
    fn basculer(&mut self) {
        // Pas de jeu : on va et vient entre l'app compagne et glauncher — app
        // devant, la cible est la bibliothèque ; bibliothèque devant (ou app
        // seule sans bibliothèque ouverte), la cible est l'app. Sans ce retour,
        // `BASCULER` réactivait l'app déjà devant et l'on n'avait aucun chemin
        // vers glauncher depuis le panneau (signalé le 06/12/2026).
        if self.bascule_jeu.is_none() {
            let Some(app) = self.bascule_app.clone() else {
                self.status = "BASCULER: JEU OU APP ABSENT".to_string();
                return;
            };
            let vers_launcher = cible_bascule_sans_jeu(
                self.bascule_sur_app,
                self.bascule_launcher.is_some(),
            );
            let cible = if vers_launcher {
                self.bascule_launcher.clone().unwrap_or(app)
            } else {
                app
            };
            let ok = self.activer_par_uuid(&cible.uuid);
            self.status = if ok {
                format!("BASCULE: {}", cible.titre())
            } else {
                "BASCULE: ECHEC KWIN".to_string()
            };
            // le panneau reste ouvert : le libellé dit la cible du tour suivant
            if ok {
                self.bascule_sur_app = !vers_launcher;
            }
            println!("BASCULE app seule -> {} ok={ok}", cible.titre());
            self.dirty = true;
            return;
        }
        if self.bascule_app.is_none() {
            self.status = "BASCULER: JEU OU APP ABSENT".to_string();
            return;
        }
        // sur l'app → on revient au jeu ; sur le jeu → on va à l'app
        let vers_app = !self.bascule_sur_app;
        if self.echanger(vers_app) {
            // le panneau RESTE ouvert (demandé le 29/11/2026) : la bascule est
            // un réglage du quotidien (son du jeu, retour au jeu), on ne veut
            // pas rouvrir Home à chaque aller-retour.
            self.dirty = true;
        }
    }

    /// Cœur de la bascule jeu ⇄ app, sans panneau : script KWin (le plein
    /// écran du jeu est retiré en allant vers l'app, remis en revenant) puis
    /// le son du jeu. Renvoie `false` si KWin n'a pas pris le script.
    fn echanger(&mut self, vers_app: bool) -> bool {
        let (Some(jeu), Some(app)) = (self.bascule_jeu.clone(), self.bascule_app.clone()) else {
            return false;
        };
        let cible = if vers_app { &app } else { &jeu };
        let jeu_plein_ecran = !vers_app;
        let plugin = self.nom_plugin("bascule");
        let Some(kbus) = &self.kbus else {
            self.status = "BASCULER: KWIN INJOIGNABLE".to_string();
            return false;
        };
        let script = script_bascule(&jeu.uuid, &cible.uuid, jeu_plein_ecran);
        let chemin = format!("/tmp/opencode/kwin-bascule-{}.js", std::process::id());
        if std::fs::write(&chemin, script).is_err() {
            self.status = "BASCULER: ECRITURE IMPOSSIBLE".to_string();
            return false;
        }
        if !kbus.un_shot(&chemin, &plugin) {
            self.status = "BASCULER: ECHEC KWIN".to_string();
            return false;
        }
        // Le son suit la fenêtre : en allant vers l'app, le jeu passe en
        // sourdine (sinon les deux se superposent) ; au retour il est rendu, et
        // l'app continue de sonner — on entend les deux.
        let muets = self.muter_jeu(vers_app);
        self.jeu_muet = vers_app;
        // l'état de focus suit la bascule : le libellé du panneau (resté
        // ouvert) dit alors la bonne cible au tour suivant
        self.bascule_sur_app = vers_app;
        self.status = format!(
            "BASCULE: {} ({} flux {})",
            cible.titre(),
            muets,
            if vers_app { "coupés" } else { "rendus" }
        );
        println!(
            "BASCULE -> {} (jeu plein écran: {}, {muets} flux en sourdine: {vers_app})",
            cible.titre(),
            jeu_plein_ecran
        );
        true
    }

    /// Bascule demandée hors panneau (Home+L2 / Home+R2, commande `bascule`
    /// du déclencheur). Deux cas :
    ///
    /// - un jeu tourne et une application compagne est ouverte → bascule jeu
    ///   ⇄ app, la **direction** choisissant la cible (R2 vers l'app, L2 vers
    ///   le jeu, comme dans le panneau) ; si la cible est déjà devant, rien ne
    ///   se passe ;
    /// - sinon (bureau, ou aucun jeu) → cyclage de **toutes** les fenêtres dans
    ///   l'ordre où elles sont empilées, R2 en avant, L2 en arrière.
    fn bascule_combo(&mut self, sens: i32) {
        // le jeu a pu démarrer depuis le dernier rafraîchissement du panneau :
        // sans relecture, `running.txt` n'était pas encore connu et la bascule
        // aurait cyclé les fenêtres au lieu de passer à l'app
        self.rafraichir_jeu();
        self.refresh_bascule();
        if self.bascule_jeu.is_some() && self.bascule_app.is_some() {
            // Pas de garde « déjà sur la cible » : une app lancée pendant une
            // partie devient active **sous** la fenêtre plein écran du jeu, donc
            // `bascule_sur_app` est vrai alors que l'écran montre le jeu. La
            // direction demandée s'applique toujours — rejouer la même est
            // idempotente (plein écran, activation, sourdine).
            self.echanger(sens > 0);
            return;
        }
        // AUCUN jeu, mais une app compagne : la bascule va et vient entre
        // l'app et le LAUNCHER (25/11/2026) — depuis la canapé, « BASCULER »
        // doit ramener à la bibliothèque, pas cycler des fenêtres au hasard.
        // La liste est **relue ici** : `self.fenetres` n'est remplie que par la
        // page FENETRES, donc glauncher n'y était jamais et la bascule cyclait
        // (signalé le 29/11/2026).
        if self.bascule_jeu.is_none() {
            if let Some(app) = self.bascule_app.clone() {
                let liste = self.lire_fenetres().unwrap_or_default();
                let cible = if self.win.class == "glauncher" {
                    Some(app)
                } else {
                    liste.iter().find(|f| f.class == "glauncher").cloned()
                };
                if let Some(f) = cible {
                    let ok = self.activer_par_uuid(&f.uuid);
                    self.status = if ok {
                        format!("BASCULE: {}", f.titre())
                    } else {
                        "BASCULE: ECHEC KWIN".to_string()
                    };
                    println!("BASCULE launcher<->app -> {} ok={ok}", f.titre());
                    return;
                }
            }
        }
        self.cycler_fenetres(sens);
    }

    /// En console, pendant une partie, le cycle L2/R2 ne doit pas tomber sur
    /// l'écran noir de glauncher resté derrière le jeu : ce n'est pas une cible
    /// de bascule, et y aller affiche juste du noir et masque le jeu.
    fn masquer_launcher_au_cycle(&self) -> bool {
        self.session_console && !lire_jeux_actifs().is_empty()
    }

    /// Active la fenêtre suivante (`sens > 0`) ou précédente dans la pile —
    /// script KWin jetable, même ancre que le cyclage du panneau (UUID de la
    /// fenêtre active, jamais devinée).
    fn cycler_fenetres(&mut self, sens: i32) {
        let plugin = self.nom_plugin("cycle");
        let Some(kbus) = &self.kbus else {
            println!("CYCLE: KWIN INJOIGNABLE");
            return;
        };
        let script = CYCLE_JS
            .replace("__CIBLE__", &self.win.uuid)
            .replace("__SENS__", &sens.to_string())
            .replace(
                "__MASQUER_LAUNCHER__",
                if self.masquer_launcher_au_cycle() { "true" } else { "false" },
            );
        let chemin = format!("/tmp/opencode/kwin-cycle-{}.js", std::process::id());
        if std::fs::write(&chemin, script).is_err() {
            println!("CYCLE: ECRITURE IMPOSSIBLE");
            return;
        }
        println!("CYCLE sens={sens} ok={}", kbus.un_shot(&chemin, &plugin));
    }

    /// Met en sourdine (ou rend) le son du jeu, flux par flux.
    ///
    /// Une seule application compagne à la fois en session console : ouvrir
    /// une app ferme les autres (`scripts/fermer-applis`, qui épargne celle
    /// qu'on va activer). Demandé le 29/11/2026 : plusieurs apps pouvaient
    /// tourner ensemble en mode jeu (Gablue TV + YouTube + Jellyfin).
    ///
    /// Depuis le 07/12/2026 la même règle remplace les **frontends** : ouvrir
    /// Steam ferme ES-DE, ouvrir ES-DE ferme Steam. La bibliothèque, elle,
    /// épargne Steam — y revenir ne doit pas tuer Big Picture ni son jeu.
    fn fermer_autres_applis(&mut self, sauf: &str) {
        if !self.session_console {
            return;
        }
        let sauf = sauf.replace(' ', "");
        let sauf = if sauf == "GLAUNCHER" {
            "GLAUNCHER,STEAM".to_string()
        } else {
            sauf
        };
        lancer_script("FERMERAPPLIS", &[&sauf]);
        println!("APPLI {sauf}: fermeture des autres applis");
    }

    /// Le jeu émet-il encore ? Si oui, il passe en sourdine : c'est ce qu'on
    /// veut dès qu'une application passe devant lui (BASCULER, ou une appli
    /// choisie dans la page APPLIS — demandé le 29/11/2026). Sans jeu, rien.
    fn couper_jeu_si_actif(&mut self) {
        if self.bascule_jeu.is_none() || self.jeu_muet {
            return;
        }
        let muets = self.muter_jeu(true);
        self.jeu_muet = true;
        self.status = format!("JEU EN SOURDINE ({muets} flux)");
        println!("JEU EN SOURDINE applis devant ({muets} flux)");
    }

    /// Muet et pas volume à 0 : le jeu garde son réglage, le retour est exact.
    /// Renvoie le nombre de flux touchés — 0 signifie « le jeu n'émet rien »
    /// (jeu en pause, son coupé dans le jeu), pas une erreur.
    fn muter_jeu(&mut self, muet: bool) -> usize {
        let Some(jeu) = self.bascule_jeu.clone() else {
            return 0;
        };
        if jeu.pid <= 1 {
            return 0;
        }
        let jeux = lire_jeux_actifs();
        let flux = fluxs_du_jeu(&jeux, jeu.pid, &audio::flux());
        let mut faits = 0;
        for f in &flux {
            if audio::muet(f.index, muet) {
                faits += 1;
            }
        }
        faits
    }

    fn refresh_sons(&mut self) {
        // crochet de banc : deux flux factices, pour photographier les lignes
        // de volume sans lancer un jeu et une vidéo (`GPAD_SON_DEMO=1`)
        if std::env::var_os("GPAD_SON_DEMO").is_some() {
            self.son_jeu = Some(audio::Flux {
                index: 9001,
                pid: 1,
                nom: "gwine".to_string(),
                pourcent: 80,
                mute: false,
                sink: 0,
            });
            self.son_app = Some(audio::Flux {
                index: 9002,
                pid: 2,
                nom: "VacuumTube".to_string(),
                pourcent: 35,
                mute: false,
                sink: 0,
            });
            return;
        }
        let flux = audio::flux();
        let jeux = lire_jeux_actifs();
        let son_jeu = self
            .jeu_actif()
            .and_then(|actif| flux_jeu_actif(&jeux, actif, &flux));
        self.son_jeu = son_jeu;
        // l'app compagne se reconnaît à son PID (tvqt joue par un mpv enfant :
        // son flux s'appelle « mpv », pas « Gablue TV » — vécu 29/11/2026)
        self.son_app = match self.bascule_app.as_ref() {
            Some(app) => flux_app(&flux, app),
            None => flux
                .iter()
                .find(|f| !f.nom.is_empty() && audio::est_compagne(&f.nom))
                .cloned(),
        };
        println!(
            "SON jeu={:?} app={:?}",
            self.son_jeu.as_ref().map(|f| (f.index, f.pourcent)),
            self.son_app.as_ref().map(|f| (f.index, f.pourcent))
        );
    }

    /// Exécute l'entrée sélectionnée. Ce qui n'est pas câblé le dit
    /// franchement plutôt que de faire semblant.
    fn run_item(&mut self) {
        // une page peut être vide (aucune fenêtre listée) : ne rien faire
        if self.selected >= self.liste().len() {
            self.status = "LISTE VIDE".to_string();
            return;
        }
        let item = self.liste()[self.selected];
        println!("SELECT {}", item.nom());
        // Entrées irréversibles : le premier A arme (la ligne passe en rouge
        // avec « ? »), le second exécute. Naviguer désarme.
        if let Entree::Action(nom) = item {
            if demande_confirmation(nom) && self.arme.as_deref() != Some(nom) {
                self.arme = Some(nom.to_string());
                let libelle = match (nom, self.dispo().app_active) {
                    ("FERMER L'APPLICATION", Some(app)) => format!("FERMER {app}"),
                    _ => nom.to_string(),
                };
                self.status = format!("{libelle} ? (A pour confirmer)");
                println!("ARME {nom}");
                return;
            }
        }
        // Oublier l'appairage : confirmation explicite à la manette (la ligne
        // passe en rouge avec le rappel CONFIRMER ; naviguer désarme).
        if item == Entree::ManetteOublier {
            let mac = self.manettes_mac.clone().unwrap_or_default();
            let cle = format!("OUBLIER:{mac}");
            if self.arme.as_deref() != Some(cle.as_str()) {
                self.arme = Some(cle);
                self.status = "OUBLIER L'APPAIRAGE ? (A pour confirmer)".to_string();
                println!("ARME OUBLIER {mac}");
                return;
            }
        }
        // Un frontend remplace l'autre (`frontend_remplace`) : s'il a un jeu à
        // l'écran, le fermer le tuerait (émulateur d'ES-DE, jeu Steam déclaré
        // ou non). On ne le devine que par les fenêtres — même geste que les
        // sorties de session, second appui.
        if let Entree::Appli(nom) = item {
            if let Some(autre) = frontend_remplace(nom) {
                // Un appui sur un frontend **déjà ouvert** ne fait que
                // l'activer : il ne ferme rien, donc rien à confirmer.
                if self.arme.as_deref() != Some(nom)
                    && self.fenetre_appli(nom).is_none()
                    && self.frontend_joue(autre)
                {
                    self.arme = Some(nom.to_string());
                    self.status = format!("{autre} A UN JEU — A POUR FERMER ET LANCER {nom}");
                    println!("APPLI {nom}: {autre} joue, confirmation demandee");
                    return;
                }
            }
        }
        // Fermer l'application compagne derrière le jeu : même confirmation
        // armée que les autres fermetures (second appui).
        if item == Entree::FermerAppli && self.arme.as_deref() != Some(CLE_FERMER_APPLI) {
            let nom = self.dispo().app_compagne.unwrap_or("L'APPLICATION");
            self.arme = Some(CLE_FERMER_APPLI.to_string());
            self.status = format!("FERMER {nom} ? (A pour confirmer)");
            println!("ARME {CLE_FERMER_APPLI} ({nom})");
            return;
        }
        self.arme = None;
        match item {
            // les lignes de réglage n'ont rien à valider : gauche/droite agit
            Entree::Titre(_)
            | Entree::ScanEtat
            | Entree::ScanTrouves
            | Entree::ManettesRecherche
            | Entree::ManettesMessage
            | Entree::ManettesVide
            | Entree::ManetteTitre
            | Entree::ReseauMessage
            | Entree::ReseauVide
            | Entree::AudioMessage
            | Entree::AudioAppliTitre
            | Entree::AudioSection(_)
            | Entree::AudioVide(_) => {}
            Entree::ScanReseau => self.reseau_scanner(),
            Entree::Filaire(i) => self.reseau_activer_filaire(i),
            Entree::Wifi(i) => self.reseau_activer_wifi(i),
            Entree::AudioSortie(i) => self.audio_activer_sortie(i),
            Entree::AudioEntree(i) => self.audio_activer_entree(i),
            Entree::AudioAppli(i) => self.entrer_audio_appli(i),
            Entree::ScanManettes => {
                if self.manettes_scan_en_cours {
                    self.arreter_scan_manettes(true);
                } else {
                    self.demarrer_scan_manettes();
                }
            }
            Entree::Manette(i) => self.entrer_manette(i),
            Entree::ManettePrimaire => self.lancer_action_manette(),
            Entree::ManetteOublier => self.lancer_oublier_manette(),
            Entree::Volume => self.toggle_mute(),
            Entree::VolumeJeu => self.muter_flux(Cible::Jeu),
            Entree::VolumeApp => self.muter_flux(Cible::App),
            Entree::Basculer => self.basculer(),
            Entree::FermerAppli => {
                if self.fermer_appli_compagne() {
                    self.request_close();
                }
            }
            Entree::Fps => self.status = "FPS: GAUCHE/DROITE".to_string(),
            Entree::Duree => self.status = "DUREE REPLAY: GAUCHE/DROITE".to_string(),
            Entree::Codec
            | Entree::Qualite
            | Entree::ShotFormat
            | Entree::ShotQualite
            | Entree::Reso
            | Entree::FpsRec
            | Entree::Curseur
            | Entree::AutoReplay => self.status = "GAUCHE/DROITE POUR REGLER".to_string(),
            Entree::Mango => self.regler(1),
            Entree::Style => self.basculer_style(),
            Entree::Booster => self.basculer_booster(),
            Entree::Appli(nom) => {
                // un lanceur de jeux (bibliothèque ou ES-DE) par-dessus un
                // jeu plein écran = écran noir / partie interrompue (signalé
                // le 29/11/2026) : refusé même si la ligne est encore
                // affichée le temps d'une passe de rafraîchissement
                if lanceur_de_jeu(nom) && !lire_jeux_actifs().is_empty() {
                    self.status = format!("{nom}: JEU EN COURS");
                    println!("APPLI {nom} refusee (jeu en cours)");
                    return;
                }
                // Appui répété pendant que l'appli démarre : elle n'est pas
                // encore visible par `pgrep`, donc le script la relancerait.
                // On ignore tout appui sur la même entrée pendant 2,5 s.
                if let Some((dernier, quand)) = &self.derniere_appli {
                    if dernier == nom && quand.elapsed() < Duration::from_millis(2500) {
                        self.status = format!("{nom}: DEJA EN COURS");
                        println!("APPLI {nom} ignoree (delai)");
                        return;
                    }
                }
                self.derniere_appli = Some((nom.to_string(), Instant::now()));
                // Déjà ouverte : on l'active. Un second appui ne doit JAMAIS
                // la fermer (contrairement à l'ancienne bascule).
                if let Some(f) = self.fenetre_appli(nom) {
                    // en console, une seule app compagne : on ferme les autres
                    // avant d'activer celle-ci
                    self.fermer_autres_applis(nom);
                    let ok = self.activer_par_uuid(&f.uuid);
                    self.status = if ok {
                        format!("{nom}: ACTIVE")
                    } else {
                        format!("{nom}: ACTIVATION KO")
                    };
                    println!("APPLI {nom} active uuid={} ok={ok}", f.uuid);
                    // l'app passe devant le jeu : son son se tait tout de
                    // suite, comme par BASCULER (demandé le 29/11/2026)
                    if ok {
                        self.couper_jeu_si_actif();
                    }
                    // le panneau a fait son travail : il se retire, il ne
                    // reste pas par-dessus l'appli qu'on vient de choisir
                    if ok {
                        self.request_close();
                    }
                    return;
                }
                let script = match nom {
                    "GLAUNCHER" => "toggle-glauncher",
                    "EMULATIONSTATION" => "toggle-es",
                    "STEAM" => "toggle-steam",
                    "YOUTUBE" => "toggle-yt",
                    "GABLUE TV" => "toggle-tv",
                    "JELLYFIN" => "toggle-jellyfin",
                    _ => "",
                };
                if script.is_empty() {
                    self.status = format!("{nom}: RIEN A FAIRE");
                } else {
                    // en console, une seule app compagne à la fois, et le son
                    // du jeu se tait comme par BASCULER (demandé le 29/11/2026)
                    self.fermer_autres_applis(nom);
                    self.couper_jeu_si_actif();
                    self.status = lancer_appli(script);
                    // choix fait : l'overlay se ferme tout de suite, l'appli
                    // démarre derrière (constaté : il restait affiché par-dessus
                    // le jeu lancé)
                    self.request_close();
                }
            }
            // A sur une catégorie : on l'ouvre (aucun redémarrage de liste,
            // juste la page qui change ; le gate BPF suit le panneau, pas la
            // profondeur du menu)
            Entree::SousMenu(_, cat) => self.entrer_categorie(cat),
            // A sur le nom de la fenêtre : proposer de la fermer ou de
            // basculer son plein écran (sur toutes les pages)
            // sans fenêtre active, la boîte n'aurait rien à fermer : on va
            // directement chercher une fenêtre
            Entree::Fenetre if !self.a_fenetre() => {
                self.status = "AUCUNE FENETRE: CHOISIR".to_string();
                println!("SELECT FENETRE (aucune)");
                self.charger_fenetres();
            }
            // fenêtre active : page dédiée (même présentation que la liste des
            // fenêtres — plus de boîte flottante)
            Entree::Fenetre => {
                if self.page != Page::Fenetre {
                    self.fen_page_retour = self.page;
                }
                self.aller_page(Page::Fenetre, 1);
            }
            Entree::Autre(i) => self.activer_fenetre(i),
            Entree::Action(nom) => match nom {
                // choix d'une fenêtre parmi celles d'KWin (l'ancien A sur
                // l'en-tête) : la boîte de l'en-tête ne sert plus qu'aux
                // actions de la fenêtre courante
                "CHOISIR FENETRE" => self.charger_fenetres(),
                "CAPTURE ECRAN" => {
                    // même script que le combo Home+droite : capture + son
                    match std::env::var("SCREENSHOT") {
                        Ok(sc) if std::path::Path::new(&sc).exists() => {
                            self.status = match std::process::Command::new("/usr/bin/sh")
                                .arg("-c")
                                .arg(format!("'{sc}'"))
                                .spawn()
                            {
                                Ok(_) => "CAPTURE: ENVOYEE".to_string(),
                                Err(e) => format!("CAPTURE KO: {e}"),
                            };
                        }
                        _ => self.status = "SCREENSHOT NON CONFIGURE".to_string(),
                    }
                }
                "VRR" => {
                    // bascule, puis on relit l'état réel (kscreen applique de
                    // façon asynchrone : le script attend avant de répondre)
                    self.status = run_script_args("VRR", &["toggle"]);
                    self.refresh_vrr();
                    println!("VRR {}", if self.vrr_on { "auto" } else { "desactive" });
                }
                "ACTIVER LE REPLAY" | "ARRETER LE REPLAY" => {
                    // Indépendant de l'enregistrement : un seul pipeline encode,
                    // l'anneau TS et le mp4 écrivent côte à côte. On démarre ou
                    // on arrête le buffer même pendant une capture.
                    self.status = if self.replay_active {
                        "REPLAY: ARRET".to_string()
                    } else {
                        "REPLAY: DEMARRAGE".to_string()
                    };
                    if self.replay_active {
                        lancer_script("REPLAY", &["stop"]);
                    } else {
                        lancer_script_env(
                            "REPLAY",
                            &["start"],
                            &[("REPLAY_SEC", REPR_OPTS[self.repr_idx].0)],
                        );
                    }
                    self.replay_active = !self.replay_active;
                    self.maj_accueil();
                    self.replay_attente = Some(Instant::now() + Duration::from_secs(6));
                    println!("REPLAY {}", if self.replay_active { "start" } else { "stop" });
                }
                "SAUVER REPLAY" => {
                    // le buffer doit tourner : la ligne le dit (INACTIF) plutôt
                    // que de disparaître, on garde une place stable dans le menu
                    if !self.replay_active {
                        self.status = "REPLAY: INACTIF".to_string();
                        println!("SAUVER REPLAY refuse (buffer arrete)");
                        return;
                    }
                    let node = self.pad_path.clone().unwrap_or_default();
                    lancer_script_env("REPLAY", &["save"], &[("PAD_NODE", &node)]);
                    self.status = "REPLAY: SAUVEGARDE".to_string();
                    println!("REPLAY save (ligne sauver)");
                }
                "ENREGISTRER UNE VIDEO" => match std::env::var("RECORDER") {
                    Ok(r) if std::path::Path::new(&r).exists() => {
                        if self.rec_active {
                            // arrêt : rien ne se filme, le panneau peut rester
                            // (détaché : la finalisation du fichier peut attendre)
                            match std::process::Command::new("/usr/bin/sh")
                                .arg("-c")
                                .arg(format!("'{r}' toggle"))
                                .spawn()
                            {
                                Ok(_) => self.status = "ENREGISTRER: ARRET".to_string(),
                                Err(e) => self.status = format!("ENREGISTRER KO: {e}"),
                            }
                        } else {
                            // démarrage : le panneau se ferme AVANT, sinon il se
                            // filme lui-même (même règle que Home+gauche)
                            self.combo_apres = Some(Apres::Record);
                            self.status = "ENREGISTREMENT: FERMETURE".to_string();
                            println!("ENREGISTRER -> fermeture puis record");
                            self.request_close();
                        }
                    }
                    _ => self.status = "RECORDER NON CONFIGURE".to_string(),
                },
                "PLEIN ECRAN" => self.basculer_plein_ecran(),
                "FERMER" | "FERMER LE JEU" | "FERMER L'APPLICATION" => {
                    // la cible n'existe plus : le panneau se retire au lieu de
                    // rester par-dessus le bureau (demandé le 01/12/2026) ; un
                    // échec du kill le laisse ouvert pour lire le statut
                    if self.fermer_fenetre() {
                        self.request_close();
                    }
                }
                FORCER_FERMETURE => {
                    // le jeu survit à sa fenêtre : on vise CE jeu, jamais
                    // `killthemall` (qui emporterait les autres jeux et les
                    // émulateurs) ; le panneau se retire si le geste a porté
                    if self.forcer_fermeture() {
                        self.request_close();
                    }
                }
                "RELANCER LE JEU" => {
                    // ferme le jeu (même logique que FERMER LE JEU) puis
                    // relance la même partie ; le panneau se retire, la
                    // relance attend la mort des processus dans le script
                    if self.relancer_jeu() {
                        self.request_close();
                    }
                }
                "TOUT FERMER" => {
                    // killthemall : jeux Windows/Wine/émulateurs de l'utilisateur.
                    // Après fermeture : le menu ne doit pas rester à l'écran
                    // pendant que les jeux meurent.
                    self.status = "TOUT FERMER".to_string();
                    self.combo_apres = Some(Apres::ToutFermer);
                    println!("CONSOLE killthemall");
                    self.request_close();
                }
                "REDEMARRER" => {
                    self.status = "REDEMARRAGE".to_string();
                    self.combo_apres = Some(Apres::Reboot);
                    println!("CONSOLE reboot");
                    self.request_close();
                }
                "MISE EN VEILLE" => {
                    self.status = "VEILLE".to_string();
                    self.combo_apres = Some(Apres::Veille);
                    println!("CONSOLE suspend");
                    self.request_close();
                }
                "ETEINDRE" => {
                    self.status = "EXTINCTION".to_string();
                    self.combo_apres = Some(Apres::Eteindre);
                    println!("CONSOLE poweroff");
                    self.request_close();
                }
                "MANETTES BLUETOOTH" => self.entrer_manettes(),
                "OPTIONS AUDIO" => self.entrer_audio(),
                "OPTIONS RESEAU" => self.entrer_reseau(),
                "RECHERCHER UNE MANETTE" => self.demarrer_scan_manuel(),
                "ARRETER LE SCAN" => self.arreter_scan_manuel(),
                "DECONNECTER LA MANETTE" => {
                    // Le menu se retire TOUT DE SUITE : `bluetoothctl` peut
                    // mettre une seconde à rendre la main, et l'ancien appel
                    // bloquant laissait le menu à l'écran jusqu'à la disparition
                    // effective de la manette (constaté). La commande part
                    // détachée, donc rien à différer : `gpad-trigger` peut tuer
                    // le résident dès que la manette part sans perdre l'action.
                    let mac = self.pad_bt.clone().unwrap_or_default();
                    println!("BT DISCONNECT {mac}");
                    self.status = bluetooth_disconnect(&mac);
                    self.request_close();
                }
                "MODE JEU" | "MODE BUREAU" => {
                    // la bascule tue la session : le panneau doit avoir
                    // disparu avant (même règle que les sorties)
                    let (apres, mode) = if nom == "MODE JEU" {
                        (Apres::ModeJeu, "console")
                    } else {
                        (Apres::ModeBureau, "bureau")
                    };
                    self.status = format!("BASCULE {nom}");
                    self.combo_apres = Some(apres);
                    println!("SYSTEME bascule {mode}");
                    self.request_close();
                }
                "FERMER LA SESSION" => {
                    // rien à filmer ici, mais le menu ne doit pas rester à
                    // l'écran pendant que les applications se ferment
                    self.status = "FERMETURE SESSION".to_string();
                    self.combo_apres = Some(Apres::DeconnecterSession);
                    println!("CONSOLE fermeture de session");
                    self.request_close();
                }
                "CLAVIER VIRTUEL" => self.clavier_virtuel(),
                "MODE SOURIS" => self.mouse_toggle(),
                _ => self.status = format!("{nom}: RIEN A FAIRE"),
            },
        }
    }

    /// État de l'enregistreur, lu sur la socket de `gpad-rec` (plus de
    /// `pgrep`, plus de fichier d'état : le démon est la seule vérité).
    fn refresh_recorder(&mut self) {
        let etat = capture::etat();
        let rec = etat.as_ref().is_some_and(|e| e.recording);
        if rec != self.rec_active {
            self.rec_active = rec;
            // à l'ouverture du panneau pendant une capture, on nomme le fichier
            if rec && let Some(e) = etat.as_ref() {
                let nom = std::path::Path::new(&e.file)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if !nom.is_empty() {
                    self.status = format!("REC: {nom}");
                }
            }
            self.dirty = true;
        }
        self.rec_fichier = etat.as_ref().map(|e| e.file.clone()).unwrap_or_default();
        // réglage en attente : le démon garde la config jusqu'à la fermeture du
        // mp4 (changer le codec au milieu finaliserait le fichier en cours)
        let attente = etat.as_ref().is_some_and(|e| e.pending);
        if attente != self.rec_pending {
            self.rec_pending = attente;
            self.status = if attente {
                "REGLAGE: APPLIQUE APRES L'ENREGISTREMENT".to_string()
            } else {
                "REGLAGE: APPLIQUE".to_string()
            };
            self.dirty = true;
        }
        // durée du buffer : le démon fait foi (le déclencheur peut la changer)
        if let Some(s) = etat.as_ref().map(|e| e.replay_sec)
            && let Some(i) = REPR_OPTS.iter().position(|(_, v)| *v as i32 == s)
            && i != self.repr_idx
        {
            self.repr_idx = i;
            self.dirty = true;
        }
        // compteur : le démon donne l'âge de l'enregistrement (juste même si le
        // panneau a été fermé/rouvert pendant la capture)
        self.rec_start = etat
            .as_ref()
            .filter(|e| e.recording && e.t >= 1.0)
            .and_then(|e| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_secs().saturating_sub(e.t as u64))
            });
        let secs = match self.rec_start {
            Some(t0) => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs().saturating_sub(t0))
                .unwrap_or(0),
            None => 0,
        };
        if secs != self.rec_secs {
            self.rec_secs = secs;
            self.dirty = true;
        }
    }


    /// Lance un glissement (marge droite : négatif = hors écran à droite).
    fn slide(&mut self, from: i32, to: i32, ms: u64) {
        if !self.side {
            return; // plein écran : pas de glissement, ça n'aurait pas de sens
        }
        let ms = if self.slide_ms > 0 { self.slide_ms } else { ms };
        self.anim = Some(Anim {
            start: Instant::now(),
            dur: Duration::from_millis(ms),
            from,
            to,
        });
    }

    /// Avance l'animation de changement de page ; true tant qu'elle tourne.
    fn tick_page(&mut self) -> bool {
        let Some((_, _, t0, _)) = self.pdep else {
            return false;
        };
        if t0.elapsed() >= Duration::from_millis(180) {
            self.pdep = None;
            self.dirty = true;
            return false;
        }
        self.dirty = true;
        true
    }

    /// Avance l'animation ; renvoie true tant qu'elle tourne.
    fn tick_anim(&mut self) -> bool {
        let Some(anim) = &self.anim else { return false };
        let t = anim.start.elapsed().as_secs_f32() / anim.dur.as_secs_f32();
        let (to, done) = (anim.to, t >= 1.0);
        if done {
            self.set_off(to);
            self.anim = None;
            return false;
        }
        // ease-out cubic : départ franc, arrivée douce
        let e = 1.0 - (1.0 - t).powi(3);
        let v = anim.from as f32 + (to - anim.from) as f32 * e;
        self.set_off(v.round() as i32);
        true
    }

    /// Avance le fondu ; `true` tant qu'il tourne.
    fn tick_fondu(&mut self) -> bool {
        let Some(f) = &self.fondu else { return false };
        let t = f.start.elapsed().as_secs_f32() / f.dur.as_secs_f32();
        let (de, vers) = (f.de, f.vers);
        // ease-out cubic, comme le glissement
        let e = 1.0 - (1.0 - t.min(1.0)).powi(3);
        self.opacite = de + (vers - de) * e;
        self.dirty = true;
        if t >= 1.0 {
            self.opacite = vers;
            self.fondu = None;
            return false;
        }
        true
    }

    /// Décalage horizontal du panneau. 0 = visible, panel_w = hors écran à droite.
    fn set_off(&mut self, v: i32) {
        if !self.side {
            return;
        }
        if self.off != v {
            self.off = v;
            self.dirty = true;
        }
    }

    /// Vrai si l'événement est une **entrée voulue** : un bouton appuyé, une
    /// direction de D-pad, ou un stick sorti de sa zone morte. Le bruit de
    /// repos d'un stick (±quelques unités sur 32 767) ne compte pas.
    fn entree_significative(&self, type_: u16, code: u16, value: i32) -> bool {
        match (type_, code) {
            (EV_KEY, _) => value == 1,
            (EV_ABS, ABS_HAT0X) | (EV_ABS, ABS_HAT0Y) => value != 0,
            (EV_ABS, ABS_X) => {
                let (mn, mx) = self.abs_x;
                let demi = (mx - mn) / 2;
                (value - (mn + demi)).abs() > demi / 5
            }
            (EV_ABS, ABS_Y) => {
                let (mn, mx) = self.abs_y;
                let demi = (mx - mn) / 2;
                (value - (mn + demi)).abs() > demi / 5
            }
            _ => false,
        }
    }

    /// Ferme le panneau (ou le menu système) si la manette n'a pas bougé depuis
    /// `inactivite`. Appelée à chaque tour de boucle.
    fn surveiller_inactivite(&mut self) {
        if self.attente || self.scan_actif {
            return;
        }
        if self.inactivite.is_zero() || self.closing || !self.visible {
            return;
        }
        if self.derniere_activite.elapsed() >= self.inactivite {
            println!(
                "CLOSE (inactivite {}s)",
                self.inactivite.as_secs_f32().round() as u64
            );
            self.status = "INACTIVITE".to_string();
            self.request_close();
        }
    }

    fn request_close(&mut self) {
        // Scan manuel en cours : le menu reste bloqué ouvert. Seules l'action
        // ARRETER LE SCAN (qui coupe scan_actif avant d'appeler ceci) ou la
        // connexion d'une manette libèrent ; un SIGTERM/session (quitter) passe.
        if !sortie_menu_autorisee(self.scan_actif, self.quitter) {
            println!("CLOSE ignore (scan manuel en cours)");
            return;
        }
        // clavier virtuel : pas d'animation, pas de glissement de panneau —
        // on détruit sa surface et on rend la manette
        if self.kbd_ouvert {
            self.fermer_clavier();
            return;
        }
        if self.closing || !self.visible {
            return;
        }
        // fermeture du menu : ni scan, ni inventaire, ni appairage en cours ne
        // doivent survivre à l'écran (résident compris)
        self.arreter_manettes();
        self.manettes_mac = None;
        self.arreter_reseau();
        self.closing = true;
        if self.side {
            // sortie : le panneau repart vers la DROITE, hors de l'écran
            self.slide(0, self.panel_w, 140);
        } else {
            // menu système : on s'efface AVANT de démonter la surface — sinon
            // KWin anime la fermeture de la fenêtre et on voit un dézoom
            // (constaté). `running = false` attend la fin du fondu.
            self.fondu = Some(Fondu {
                start: Instant::now(),
                dur: Duration::from_millis(self.fondu_ms),
                de: self.opacite,
                vers: 0.0,
            });
        }
    }

    /* ---------- mode résident (--resident) ---------- */

    /// Crée le socket d'écoute une fois la surface prête (premier `configure`).
    /// Le déclencheur attend son apparition : elle vaut donc « panneau prêt »,
    /// et aucune commande ne peut arriver avant que la surface ait une taille.
    fn demarrer_ipc(&mut self) {
        let Some(chemin) = self.ipc_attente.take() else {
            return;
        };
        let _ = std::fs::remove_file(&chemin);
        match UnixListener::bind(&chemin) {
            Ok(l) => {
                let _ = l.set_nonblocking(true);
                self.ipc = Some(l);
                self.ipc_path = Some(chemin.clone());
                println!("IPC {chemin}");
            }
            Err(e) => eprintln!("ipc: bind {chemin}: {e}"),
        }
    }

    /// Crée la surface du panneau sur l'écran `sortie` (None = KWin choisit).
    /// Layer-shell **fige l'écran à la création** : changer d'écran impose une
    /// nouvelle surface, d'où cette méthode (démarrage et bascule de focus).
    fn creer_surface(&mut self, sortie: Option<&wl_output::WlOutput>) {
        let (Some(compositor), Some(layer_shell)) =
            (self.compositor.clone(), self.layer_shell.clone())
        else {
            eprintln!("surface: compositeur absent");
            return;
        };
        let surface = compositor.create_surface(&self.qh, ());
        // Portée « utility », pas notre nom : KWin traduit la portée d'une
        // surface layer-shell en **type de fenêtre** (`scopeToType`), et un nom
        // inconnu donne `Normal`. Or les effets d'ouverture (`scale` : échelle
        // 0.8 + fondu, `fade`) s'appliquent à toute fenêtre `normalWindow` ou
        // `dialog` : à chaque ouverture KWin animait donc le panneau par-dessus
        // notre glissement (constaté : « zoom/fondu » au lieu de la glissade
        // depuis la droite, 01/12/2026). `utility` n'est animé par aucun des
        // trois effets d'apparition (`scale`, `fade`, `fadingpopups` : ce
        // dernier ne prend que popups/OSD/splash/barres).
        // L'empilement n'est PAS touché : `LayerShellV1Window::belongsToLayer`
        // suit la couche du protocole (overlay), jamais le type de fenêtre.
        let layer = layer_shell.get_layer_surface(
            &surface,
            sortie,
            zwlr_layer_shell_v1::Layer::Overlay,
            "utility".to_string(),
            &self.qh,
            (),
        );
        if self.side {
            // panneau latéral droit, pleine hauteur, largeur fixe
            layer.set_anchor(
                zwlr_layer_surface_v1::Anchor::Top
                    | zwlr_layer_surface_v1::Anchor::Bottom
                    | zwlr_layer_surface_v1::Anchor::Right,
            );
            layer.set_size(self.panel_w as u32, 0);
        } else {
            layer.set_anchor(
                zwlr_layer_surface_v1::Anchor::Top
                    | zwlr_layer_surface_v1::Anchor::Bottom
                    | zwlr_layer_surface_v1::Anchor::Left
                    | zwlr_layer_surface_v1::Anchor::Right,
            );
            layer.set_size(0, 0); // 0 = toute la surface disponible
        }
        if self.test_margin != 0 {
            // banc : position du panneau par marge (test de faisabilité seulement)
            layer.set_margin(0, self.test_margin, 0, 0);
        }
        layer.set_exclusive_zone(-1); // ne réserve aucune place aux fenêtres
        layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        // région d'entrée vide => la souris traverse l'overlay
        let region = compositor.create_region(&self.qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        self.configured = false;
        self.off = self.panel_w;
        surface.commit();
        self.wl_surface = Some(surface);
        self.layer = Some(layer);
    }

    /// Double écran : le panneau s'ouvre sur l'écran qui a le focus. On
    /// **recrée** la surface seulement quand l'écran a changé — sinon le
    /// résident garde la sienne, mappée, donc aucune animation de KWin à
    /// repayer à chaque Home.
    fn sur_ecran_actif(&mut self) {
        // --console et les vues jetables n'ont pas de `kbus` : elles ont déjà
        // visé le bon écran à leur démarrage.
        let Some(kbus) = &self.kbus else { return };
        let Some(nom) = kbus.ecran_focus() else { return };
        if nom == self.ecran {
            return;
        }
        let Some(sortie) = self.sorties.get(&nom).cloned() else {
            // KWin connaît l'écran, Wayland ne l'a pas annoncé : ne pas viser
            // une sortie inconnue, on reste où l'on est.
            eprintln!("ECRAN {nom}: sortie wayland inconnue, panneau non deplace");
            return;
        };
        if let Some(l) = self.layer.take() {
            l.destroy();
        }
        if let Some(s) = self.wl_surface.take() {
            s.destroy();
        }
        self.ecran = nom.clone();
        self.creer_surface(Some(&sortie));
        println!("ECRAN {nom}");
    }

    /// Ouvre le panneau demandé par le déclencheur : manette du node, cibles du
    /// gate, état neuf, **glissement immédiat**. La surface est mappée depuis
    /// le démarrage (transparente, hors écran) : KWin ne rejoue pas son
    /// animation d'ouverture (elle n'a lieu qu'au map), donc aucune attente.
    /// Coupe le VRR **le temps de l'overlay** : sous Adaptive Sync le panneau
    /// scintille (signalé le 25/11/2026). Seul un réglage « automatique » est
    /// suspendu — un « désactivé » ou un « mixte » de l'utilisateur n'est pas
    /// touché — et l'état d'origine est remis à la fermeture. Le script fait
    /// `kscreen-doctor` (asynchrone, ~1 s) : lancé en fond, jamais bloquant.
    fn suspendre_vrr(&mut self) {
        if self.vrr_suspendu {
            return;
        }
        let Ok(vrr) = std::env::var("VRR") else {
            return;
        };
        if !std::path::Path::new(&vrr).exists() {
            return;
        }
        let etat = std::process::Command::new(&vrr)
            .arg("get")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if etat != "vrr=auto" {
            println!("VRR non suspendu (etat={etat})");
            return;
        }
        let _ = std::process::Command::new(&vrr).arg("off").spawn();
        self.vrr_suspendu = true;
        println!("VRR suspendu (overlay ouvert)");
    }

    fn reprendre_vrr(&mut self) {
        if !self.vrr_suspendu {
            return;
        }
        self.vrr_suspendu = false;
        if let Ok(vrr) = std::env::var("VRR") {
            let _ = std::process::Command::new(vrr).arg("on").spawn();
            println!("VRR rendu");
        }
    }

    fn ouvrir(&mut self, node: &str, cibles: &[String]) {
        // clavier ouvert : il tient la manette, un `open` ne doit pas poser le
        // panneau par-dessus (les deux surfaces se superposeraient)
        if self.visible || self.kbd_ouvert {
            return;
        }
        // double écran : la surface doit être sur l'écran au focus AVANT de
        // glisser (layer-shell l'y fige à la création)
        self.sur_ecran_actif();
        // bureau : la surface a été détruite à la fermeture, on en recrée une
        // (voir `cacher`). Le configure arrive ensuite et les tampons sont
        // refaits ; `dirty` plus bas déclenche la première image.
        if self.wl_surface.is_none() {
            let sortie = self.sorties.get(&self.ecran).cloned();
            self.creer_surface(sortie.as_ref());
        }
        if !node.is_empty() {
            self.detecter_manette(node);
            self.grab_pad(node);
        }
        if let Some(gs) = self.gate_sock.clone() {
            // les dev_t changent à chaque reconnexion : on repose la liste à
            // chaque ouverture (le démon est idempotent)
            gate_cmd(&gs, "clear");
            let mut ok = 0;
            for t in cibles {
                if gate_cmd(&gs, &format!("target {t}")) {
                    ok += 1;
                }
            }
            self.gate_nodes = ok;
            if gate_cmd(&gs, "open") {
                self.gate_on = true;
                println!("GATE open");
            }
        }
        // même point de départ qu'un processus fraîchement lancé
        self.visible = true;
        self.closing = false;
        self.slid_in = true; // pas d'attente : la surface est déjà mappée
        self.anim = None;
        self.fondu = None;
        self.opacite = 1.0;
        // au bureau la surface n'est pas mappée hors usage : la première image
        // doit être visible et non transparente (voir le bloc `configured`).
        // Le panneau latéral part **hors écran à droite** et glisse ensuite ;
        // le menu système n'utilise pas ce décalage.
        self.off = if self.side {
            self.panel_w - ENTREE_SLIVER
        } else {
            self.panel_w
        };
        self.page = Page::Accueil;
        self.selected = 0;
        // CONSOLE : le panneau s'ouvre TOUJOURS curseur sur le volume
        // (demandé le 25/11/2026) — l'accueil commence par `FERMER`, on ne
        // veut pas risquer un appui dessus en ouvrant. `self.session_console`
        // (session GablueGaming), pas `self.console` (drapeau `--console` du
        // menu système) : le panneau latéral n'est jamais lancé avec ce
        // drapeau, d'où un curseur resté sur `FERMER` jusqu'au 26/11/2026.
        if self.session_console {
            // état du jeu relu AVANT la liste : entre deux ouvertures, la
            // partie a pu disparaître (fenêtre détruite, sortie lente) et la
            // première ligne de l'accueil dépend de `jeu_publie`
            self.rafraichir_jeu();
            self.maj_accueil();
            if let Some(i) = curseur_console(self.session_console, self.liste()) {
                self.selected = i;
            }
        }
        self.fen_top = 0;
        self.page_initiale = false;
        self.depart = Instant::now();
        // le panneau a pu rester caché des minutes : sans ce reset, la passe
        // d'inactivité (10 s) le refermerait aussitôt ouvert
        self.derniere_activite = Instant::now();
        self.arme = None;
        // boutons : état neuf. Un bouton resté enfoncé à la fermeture (son
        // relâchement est parti au jeu) ne doit pas faire jeter le premier
        // appui de cette ouverture, ni hériter du rebond de la précédente
        self.touches_tenues = [false; 0x140];
        self.derniere_frappe = None;
        self.combo_apres = None;
        self.home_down = false;
        self.home_console = false;
        self.voir_console = false;
        self.status.clear();
        self.dirty = true;
        // réglages relus APRÈS la première image (pactl, scripts)
        self.a_rafraichir = true;
        // Panneau latéral : glissement d'entrée depuis la droite, lancé sur la
        // première image (déjà opaque sur ENTREE_SLIVER px). Le menu système,
        // lui, s'efface — pas de bord par lequel sortir (`fondu`).
        if self.side {
            self.slide(self.off, 0, 200);
        }
        self.suspendre_vrr();
        println!("OPEN {node}");
    }

    /// Referme sans quitter : surface transparente et hors écran, manette
    /// rendue, gate fermé. Le processus reste à l'écoute de `--ipc`.
    fn cacher(&mut self) {
        self.arreter_manettes();
        self.manettes_mac = None;
        self.arreter_reseau();
        self.visible = false;
        self.closing = false;
        self.slid_in = true;
        self.anim = None;
        self.fondu = None;
        self.opacite = 0.0;
        self.off = self.panel_w;
        // Bureau : la surface est DÉTRUITE (pas seulement démontée par
        // `attach(None)`). Plasma ne libère pas les tampons d'une surface
        // layer-shell qu'il juge invisible (`wl_buffer::Release` espacé de
        // plusieurs secondes, mesuré le 25/11/2026) ; et une surface seulement
        // démontée n'était jamais remappée au Home suivant — dessin et commit
        // bien faits (vérifié au journal), rien à l'écran. `ouvrir` en recrée
        // une neuve, opaque et en place ; le coût est un aller-retour de
        // configure, invisible à l'œil. En console, KWin libère normalement :
        // rien à changer.
        if !self.console {
            if let Some(l) = self.layer.take() {
                l.destroy();
            }
            if let Some(s) = self.wl_surface.take() {
                s.destroy();
            }
            self.configured = false;
        }
        self.arme = None;
        self.home_down = false;
        self.home_console = false;
        self.release_pad();
        if let Some(gs) = self.gate_sock.clone() {
            if self.gate_on {
                gate_cmd(&gs, "close");
                self.gate_on = false;
                println!("GATE closed");
            }
        }
        // bureau : la surface vient d'être retirée, ne rien redessiner (cela la
        // remonterait) ; en console l'image transparente reste la règle.
        self.dirty = self.console;
        self.reprendre_vrr();
        println!("HIDDEN");
        // le panneau est hors écran : les actions différées peuvent partir
        self.executer_apres();
        if self.voir_console {
            self.voir_console = false;
            if let Some(p) = self.declencheur {
                if p > 1 {
                    unsafe { libc::kill(p, libc::SIGUSR1) };
                }
            }
        }
    }

    /// Réponse à `etiquette` (IPC) : la **dernière vraie fenêtre active**
    /// appartient-elle à un jeu publié ? On lit `Partage.derniere`, pas
    /// `self.win` : ce dernier n'est rafraîchi que panneau visible, et il
    /// devient vide quand le panneau prend le focus.
    fn etiquette_jeu(&self) -> &'static str {
        let derniere = self
            .win_etat
            .as_ref()
            .and_then(|st| st.lock().ok().map(|p| p.derniere.clone()));
        etiquette_de(derniere.as_ref(), &lire_jeux_actifs())
    }

    /// Lit les commandes du déclencheur (`open <node> <cibles…>`, `close`).
    fn lire_ipc(&mut self) {
        // l'écoute sort de `self` le temps de la lecture : les commandes
        // appellent des méthodes `&mut self`
        let Some(listener) = self.ipc.take() else {
            return;
        };
        loop {
            let (mut flux, _) = match listener.accept() {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    eprintln!("ipc: accept: {e}");
                    break;
                }
            };
            // le déclencheur écrit puis ferme : une lecture suffit
            let _ = flux.set_read_timeout(Some(Duration::from_millis(200)));
            let mut brut = [0u8; 1024];
            let n = flux.read(&mut brut).unwrap_or(0);
            let ligne = String::from_utf8_lossy(&brut[..n]).trim().to_string();
            if ligne.is_empty() {
                continue;
            }
            println!("IPC {ligne}");
            let mut mots = ligne.split_whitespace();
            match mots.next() {
                Some("open") => {
                    let node = mots.next().unwrap_or("").to_string();
                    let cibles: Vec<String> = mots.map(str::to_string).collect();
                    self.ouvrir(&node, &cibles);
                }
                Some("close") => self.request_close(),
                // Home+L2 / Home+R2 hors panneau : `bascule <sens>` (-1 en
                // arrière, +1 en avant). Le résident décide (jeu ⇄ app ou
                // cyclage des fenêtres) et n'ouvre rien.
                Some("bascule") => {
                    let sens = mots.next().and_then(|v| v.parse::<i32>().ok()).unwrap_or(1);
                    self.bascule_combo(sens);
                }
                // le déclencheur demande si le panneau est ouvert avant de
                // fermer/agir (il ne peut pas le savoir autrement)
                Some("state") => {
                    let etat = if self.visible { "open" } else { "closed" };
                    let _ = flux.write_all(format!("{etat}\n").as_bytes());
                }
                // `screenshot.sh` demande si le jeu était DEVANT : une capture
                // d'application ne doit pas porter le nom du jeu (demandé le
                // 29/11/2026). `jeu` / `autre` / `inconnu`.
                Some("etiquette") => {
                    let r = self.etiquette_jeu();
                    let _ = flux.write_all(format!("{r}\n").as_bytes());
                }
                // clavier virtuel : `kbd <node>` (le résident tient déjà la
                // manette et garde son grab, aucun transfert de processus)
                Some("kbd") => {
                    let node = mots.next().unwrap_or("").to_string();
                    self.ouvrir_clavier(&node);
                }
                _ => {}
            }
        }
        self.ipc = Some(listener);
    }

    /// Action différée (enregistrement, capture, clavier, replay, extinction) :
    /// elle part seulement panneau retiré, sinon elle se filmerait dedans.
    fn executer_apres(&mut self) {
        let Some(a) = self.combo_apres.take() else {
            return;
        };
        println!("FENETRE RETIREE -> action differee");
        match a {
            Apres::Record => lancer_script("RECORDER", &["toggle"]),
            Apres::Capture => lancer_script("SCREENSHOT", &[]),
            Apres::Replay => {
                let node = self.combo_node.clone().unwrap_or_default();
                lancer_script_env("REPLAY", &["save"], &[("PAD_NODE", &node)]);
            }
            Apres::ReplayStart => {
                let node = self.combo_node.clone().unwrap_or_default();
                lancer_script_env("REPLAY", &["start"], &[("PAD_NODE", &node)]);
            }
            Apres::ReplayStop => {
                let node = self.combo_node.clone().unwrap_or_default();
                lancer_script_env("REPLAY", &["stop"], &[("PAD_NODE", &node)]);
            }
            Apres::Reboot => lancer_systeme("REBOOT", "reboot"),
            Apres::Eteindre => lancer_systeme("POWEROFF", "poweroff"),
            Apres::Veille => lancer_systeme("SUSPEND", "suspend"),
            Apres::DeconnecterSession => {
                // Un autologin armé (retour d'un MODE JEU / MODE BUREAU) relance
                // la même session à la déconnexion : plasmalogin garde
                // `Session=` en mémoire. Le helper retire la configuration et
                // redémarre le gestionnaire de connexion, seul chemin fiable
                // vers l'écran de connexion (constaté le 23/11).
                if autologin_arme() {
                    lancer_mode("greeter")
                } else {
                    lancer_deconnexion()
                }
            }
            Apres::ModeJeu => lancer_mode("console"),
            Apres::ModeBureau => lancer_mode("bureau"),
            Apres::ToutFermer => {
                // jeux Windows/émulateurs (killthemall) PUIS les applis du
                // menu Applications : c'est ce que « tout fermer » veut dire
                lancer_script("KILLTHEMALL", &[]);
                lancer_script("FERMERAPPLIS", &[]);
            }
        }
    }

    /* ---------- buffers ---------- */

    fn alloc_buffers(&mut self) {
        let Some(shm) = self.shm.clone() else { return };
        let (w, h) = self.size;
        if w <= 0 || h <= 0 {
            return;
        }
        // anciens buffers
        for b in self.buffers.drain(..) {
            unsafe { libc::munmap(b.ptr as *mut libc::c_void, b.len) };
            b.buffer.destroy();
        }
        self.free.clear();

        let stride = w * 4;
        let len = (stride * h) as usize;
        let max = 64 << 20;
        for idx in 0..2usize {
            let name = c"gpad-shm";
            let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
            if fd < 0 {
                eprintln!("memfd_create: {}", std::io::Error::last_os_error());
                return;
            }
            if len > max || unsafe { libc::ftruncate(fd, len as i64) } < 0 {
                eprintln!("ftruncate: {}", std::io::Error::last_os_error());
                unsafe { libc::close(fd) };
                return;
            }
            let ptr = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    fd,
                    0,
                )
            };
            if ptr == libc::MAP_FAILED {
                eprintln!("mmap: {}", std::io::Error::last_os_error());
                unsafe { libc::close(fd) };
                return;
            }
            let pool = shm.create_pool(unsafe { BorrowedFd::borrow_raw(fd) }, len as i32, &self.qh, ());
            let buffer = pool.create_buffer(
                0,
                w,
                h,
                stride,
                wayland_client::protocol::wl_shm::Format::Argb8888,
                &self.qh,
                idx, // data = index, renvoyé dans l'évènement Release
            );
            pool.destroy();
            unsafe { libc::close(fd) };
            self.buffers.push(ShmBuffer {
                buffer,
                ptr: ptr as *mut u8,
                len,
            });
            self.free.push(idx);
        }
        self.dirty = true;
    }

    /// Ligne de volume d'un flux audio (jeu, app compagne) : valeur à droite,
    /// curseur gradué dessous — même présentation que VOLUME GENERAL, pour
    /// qu'on voie d'un coup d'œil qu'on règle bien trois choses différentes.
    #[allow(clippy::too_many_arguments)]
    fn ligne_flux(
        &self,
        cv: &mut Canvas,
        px0: i32,
        pad: i32,
        inner: i32,
        y: i32,
        label: &str,
        flux: Option<&audio::Flux>,
        couleur: u32,
        muet_couleur: u32,
        sel: bool,
    ) {
        let (valeur, teinte) = match flux {
            Some(flux) if flux.mute => ("MUET".to_string(), muet_couleur),
            Some(flux) => (format!("{}%", flux.pourcent), couleur),
            None => ("—".to_string(), muet_couleur),
        };
        cv.text_fit(px0 + pad + 36, y, label, 3, couleur, inner - 36);
        self.valeur_droite(cv, px0 + pad + inner, y, &valeur, 2, teinte);
        self.curseur_ligne(
            cv,
            px0 + pad + 36,
            y + 40,
            inner - 36,
            21,
            flux.map(|flux| (flux.pourcent / 5) as usize).unwrap_or(0),
            sel,
        );
    }

    /// Texte aligné à droite (police à chasse fixe : 6 px par caractère).
    fn valeur_droite(&self, cv: &mut Canvas, x_droite: i32, y: i32, s: &str, scale: i32, color: u32) {
        let w = cv.largeur(s, scale);
        cv.text_fit(x_droite - w, y, s, scale, color, w + 6);
    }

    /// Tuile d'icône (36 px) d'une ligne audio : fond ardoise + pictogramme
    /// accent, ou fond vert sombre + pictogramme vert pour l'élément actif.
    fn tuile_audio(&self, cv: &mut Canvas, x: i32, y: i32, genre: GenreAudio, actif: bool) {
        let th = self.th;
        let (fond, fg) = if actif {
            (th.carte_icone_actif, th.ok)
        } else {
            (th.carte_icone, th.accent)
        };
        cv.rrect(x, y, 36, 36, 11, fond);
        match genre {
            GenreAudio::Sortie => dessiner_haut_parleur(cv, x + 6, y + 6, fg),
            GenreAudio::Hdmi => dessiner_ecran(cv, x + 6, y + 6, fg, fond),
            GenreAudio::Entree => dessiner_micro(cv, x + 6, y + 6, fg),
            GenreAudio::Appli => dessiner_note(cv, x + 6, y + 6, fg),
            GenreAudio::Manette => dessiner_manette(cv, x + 6, y + 6, fg, fond),
        }
    }

    /// Pastille d'action ou d'état à la droite d'une ligne audio : bouton
    /// plein accent (« Définir », « Choisir ») ou badge vert (« Défaut »).
    /// Retourne sa largeur.
    fn pastille_audio(
        &self,
        cv: &mut Canvas,
        x_droite: i32,
        y_centre: i32,
        texte: &str,
        fond: u32,
        couleur: u32,
    ) -> i32 {
        let ttf = self.police.is_some();
        let label = texte_dynamique(ttf, texte);
        let h = 26;
        let w = cv.largeur_brut(&label, 2) + 16;
        let x = x_droite - w;
        let y = y_centre - h / 2;
        cv.rrect(x, y, w, h, h / 2, fond);
        cv.text_brut(x + 8, y + 6, &label, 2, couleur);
        w
    }

    /// Pastille d'une ligne audio selon l'action : bouton accent si action,
    /// badge vert si l'élément est actif.
    fn pastille_action_audio(
        &self,
        cv: &mut Canvas,
        x_droite: i32,
        y_centre: i32,
        action: Option<(&str, bool)>,
    ) -> i32 {
        let th = self.th;
        let Some((label, etat)) = action else {
            return 0;
        };
        let (fond, couleur) = if etat {
            (th.ok, th.pastille_action_txt)
        } else {
            (th.accent, th.pastille_action_txt)
        };
        self.pastille_audio(cv, x_droite, y_centre, label, fond, couleur)
    }

    /// Ligne de section audio : barre d'accent, libellé en petites capitales
    /// et filet qui s'efface vers la droite.
    fn section_audio(&self, cv: &mut Canvas, px0: i32, pad: i32, inner: i32, y: i32, titre: &str) {
        let th = self.th;
        let ttf = self.police.is_some();
        let label = texte_dynamique(ttf, titre);
        cv.rrect(px0 + pad + 2, y + 14, 4, 16, 2, th.accent);
        let w = cv.largeur_brut(&label, 2);
        cv.text_brut(px0 + pad + 16, y + 15, &label, 2, th.dim);
        let x_filet = px0 + pad + 16 + w + 12;
        let x_fin = px0 + pad + inner;
        cv.filet_fondu(x_filet, y + 22, (x_fin - x_filet).max(0), 0x70, th.accent);
    }

    /// Ligne de matériel audio (sortie, entrée, application) : tuile d'icône,
    /// titre, détail et pastille d'état/action. MODERNE garde le titre sur
    /// toute la largeur et pose la pastille sur la ligne de détail ; RETRO,
    /// à chasse fixe, la pose sur la ligne de titre et garde le détail entier.
    #[allow(clippy::too_many_arguments)]
    fn ligne_audio(
        &self,
        cv: &mut Canvas,
        px0: i32,
        pad: i32,
        inner: i32,
        y: i32,
        sel: bool,
        genre: GenreAudio,
        titre: &str,
        detail: &str,
        actif: bool,
        action: Option<(&str, bool)>,
    ) {
        let th = self.th;
        let ttf = self.police.is_some();
        let (cc_txt, cc_dim) = (th.sur(th.txt, sel), th.sur(th.dim, sel));
        let tx = px0 + pad + 46;
        let x_droite = px0 + pad + inner;
        let large = inner - 42;
        let titre = texte_dynamique(ttf, titre);
        let detail = texte_dynamique(ttf, detail);
        self.tuile_audio(cv, px0 + pad + 2, y + 2, genre, actif);

        if ttf {
            if detail.is_empty() {
                // sans détail : si le titre tient à l'échelle 3 à côté de la
                // pastille, tout s'aligne sur une seule ligne centrée ; sinon
                // (nom très long) titre pleine largeur et pastille en dessous
                let wp = action
                    .map(|(l, _)| cv.largeur_brut(&texte_dynamique(true, l), 2) + 16)
                    .unwrap_or(0);
                let max_inline = large - if wp > 0 { wp + 8 } else { 0 };
                if cv.largeur_brut(&titre, 3) <= max_inline {
                    cv.text_brut(tx, y + 10, &titre, 3, cc_txt);
                    self.pastille_action_audio(cv, x_droite, y + 20, action);
                } else {
                    cv.text_reduit_brut(tx, y, &titre, 3, 2, cc_txt, large);
                    self.pastille_action_audio(cv, x_droite, y + 33, action);
                }
            } else {
                // titre pleine largeur ; la pastille va sur la ligne de détail
                cv.text_reduit_brut(tx, y, &titre, 3, 2, cc_txt, large);
                let wp = self.pastille_action_audio(cv, x_droite, y + 33, action);
                let max_detail = large - if wp > 0 { wp + 8 } else { 0 };
                cv.text_fit_brut(tx, y + 27, &detail, 2, cc_dim, max_detail.max(60));
            }
        } else if detail.is_empty() {
            // RETRO : ligne unique centrée quand il n'y a pas de détail
            let wp = self.pastille_action_audio(cv, x_droite, y + 19, action);
            let max_titre = large - if wp > 0 { wp + 8 } else { 0 };
            cv.text_fit_brut(tx, y + 12, &titre, 2, cc_txt, max_titre.max(60));
        } else {
            // RETRO : pastille sur la ligne de titre, détail sur toute la largeur
            let wp = self.pastille_action_audio(cv, x_droite, y + 7, action);
            let max_titre = large - if wp > 0 { wp + 8 } else { 0 };
            cv.text_fit_brut(tx, y, &titre, 2, cc_txt, max_titre.max(60));
            cv.text_fit_brut(tx, y + 28, &detail, 2, cc_dim, large);
        }
    }

    /// Taille du logo rendu : `(largeur, hauteur)`, ratio conservé, hauteur
    /// plafonnée à [`LOGO_MAX_H`], largeur bornée à la largeur utile du
    /// panneau. `(0, 0)` sans logo (aucun jeu glauncher actif, visuel absent).
    fn logo_taille(&self, inner: i32) -> (i32, i32) {
        let Some(ic) = &self.logo else {
            return (0, 0);
        };
        // PAS de garde `console` : le logo est justement le repère du jeu
        // lancé, et c'est en session console qu'on en a le plus besoin
        // (constaté le 25/11/2026 : le logo n'apparaissait jamais en jeu).
        if ic.w <= 0 || ic.h <= 0 || inner <= 0 {
            return (0, 0);
        }
        let th = LOGO_MAX_H.min(inner * ic.h / ic.w).max(1);
        let tw = (th * ic.w / ic.h).min(inner).max(1);
        (tw, th)
    }

    /// Décalage vertical de l'en-tête et de la liste quand le logo est affiché.
    /// `fen_visibles` en a besoin hors du dessin (le canevas emprunte `self`).
    ///
    /// L'en-tête démarre normalement à 50 px du bord haut. Avec le logo, il
    /// part de `MARGE + logo + MARGE` : le décalage vaut donc
    /// `th + 2×MARGE − 50`, ce qui donne **le même air avant et après** l'image.
    ///
    /// Le bandeau n'est réservé que si la page tient encore : une page pleine
    /// (REGLAGES avec ses sept lignes hautes) n'a pas la place, et pousser sa
    /// dernière ligne hors du panneau serait pire que de cacher le logo. La
    /// page FENETRES défile, elle s'adapte d'elle-même (`fen_visibles`).
    fn decalage_logo(&self) -> i32 {
        let (w, _) = self.size;
        let pw = if self.side {
            w as i32
        } else {
            760.min(w as i32 - 80)
        };
        let (_, th) = self.logo_taille(pw - 52);
        if th == 0 {
            return 0;
        }
        // sous 18 px de haut, l'image n'a plus d'air à elle : rien à afficher
        let bande = th + 2 * LOGO_MARGE - 50;
        if bande <= 0 {
            return 0;
        }
        if self.page == Page::Fenetres {
            return bande;
        }
        let ph = self.hauteur_cadre();
        let place = (ph - 90) - 180 - self.hauteur_contenu();
        if place >= bande { bande } else { 0 }
    }

    /// Hauteur cumulée des lignes de la page courante (mêmes hauteurs que le
    /// dessin : séparateur 52, réglage 86, ligne 46, en-tête 0).
    fn hauteur_contenu(&self) -> i32 {
        self.liste().iter().map(|e| e.hauteur()).sum()
    }

    /// Hauteur du cadre non latéral. Le **menu système grandit avec ses
    /// lignes** : 360 px fixes laissaient « ETEINDRE » passer sous l'aide
    /// depuis l'ajout de MISE EN VEILLE (constaté le 23/11). 62 = début de
    /// liste, 8 = marge avant l'aide, 74 = pied.
    fn hauteur_cadre(&self) -> i32 {
        let (_, h) = self.size;
        if self.side {
            return h as i32;
        }
        let dispo = (h as i32 - 120).max(240);
        if self.console {
            (62 + self.hauteur_contenu() + 8 + 74).min(dispo)
        } else {
            640.min(dispo)
        }
    }

    /// Nombre de lignes visibles sur la page « fenêtres » (lignes de 46 px).
    fn fen_visibles(&self) -> usize {
        let ph = self.hauteur_cadre();
        // 180 = départ de liste (sous l'en-tête et le titre de page),
        // 90 = pied + marges ; le bandeau du logo décale tout d'autant
        (((ph - 90) - (180 + self.decalage_logo())) / 46).max(1) as usize
    }

    /// Jeu dont la fenêtre est active (`None` sinon) : la seule source du nom,
    /// de l'icône et du logo affichés en haut du panneau.
    fn jeu_actif(&self) -> Option<&JeuActif> {
        self.jeu.as_ref()
    }

    /// La page FENETRE du bureau propose `RELANCER LE JEU` sous `FERMER`
    /// seulement quand l'application active est un `.wgp`/`.lgp` (gwine ou
    /// lgplaunch). Reconstruit la liste au changement et garde la ligne
    /// sélectionnée.
    fn maj_fenetre_menu(&mut self) {
        let relancer = !self.session_console
            && self.jeu.as_ref().is_some_and(jeu_relancable_wgp_lgp);
        let nouveau = fenetre_items(self.session_console, relancer);
        if nouveau == self.fen_menu {
            return;
        }
        let courant = self.fen_menu.get(self.selected).copied();
        self.fen_menu = nouveau;
        if self.page == Page::Fenetre {
            self.selected = courant
                .and_then(|c| self.fen_menu.iter().position(|e| *e == c))
                .or_else(|| {
                    (self.selected < self.fen_menu.len())
                        .then_some(self.selected)
                        .or_else(|| self.fen_menu.len().checked_sub(1))
                })
                .unwrap_or(0);
            self.arme = None;
            self.dirty = true;
            println!(
                "FENETRE MENU relancer={} ({} ligne(s))",
                relancer,
                self.fen_menu.len()
            );
        }
    }

    /// Relit les publications des lanceurs et met à jour le logo (bandeau
    /// au-dessus de l'en-tête) **et** l'icône de l'en-tête. Aucun visuel
    /// inventé : chemin absent du fichier ou image illisible = rien de changé.
    fn rafraichir_jeu(&mut self) {
        let jeux = lire_jeux_actifs();
        self.jeu = jeu_de(&jeux, self.win.pid);
        self.maj_fenetre_menu();
        // jeu publié sans fenêtre active : sa fenêtre n'est pas (ou plus) là,
        // mais son processus vit — l'accueil console peut le forcer
        let jeu_publie = self.jeu.is_none() && !jeux.is_empty();
        if jeu_publie != self.jeu_publie {
            self.jeu_publie = jeu_publie;
            // la tête de l'accueil change (fermeture de fenêtre ⇄ forcer la
            // fin du jeu) : reconstruire la liste, pas seulement repeindre
            self.maj_accueil();
            self.dirty = true;
            println!(
                "JEU {}",
                if jeu_publie {
                    "sans fenêtre (forcer la fermeture proposée)"
                } else if self.jeu.is_some() {
                    "fenêtre de jeu revenue"
                } else {
                    "plus publié"
                }
            );
        }

        // logo du jeu : c'est lui qui décale la mise en page
        let cle_logo = self
            .jeu_actif()
            .map(|jeu| jeu.logo.clone())
            .unwrap_or_default();
        if cle_logo != self.logo_cle {
            self.logo_cle = cle_logo.clone();
            self.logo = if cle_logo.is_empty() {
                None
            } else {
                lire_png(std::path::Path::new(&cle_logo))
            };
            self.dirty = true;
            match (&self.jeu, &self.logo) {
                (Some(jeu), Some(_)) => println!("LOGO {} ({})", cle_logo, jeu.slug),
                _ => println!("LOGO aucun"),
            }
        }

        // icône de l'en-tête : celle du paquet quand un jeu tourne (la fenêtre
        // d'un jeu Wine n'en porte qu'une d'exécutable), celle de la fenêtre
        // sinon. La clé évite de refaire la résolution à chaque tour.
        let cle_icone = match self.jeu_actif() {
            Some(jeu) if !jeu.icone.is_empty() => format!("jeu:{}", jeu.icone),
            _ => format!("{}|{}", self.win.desktop, self.win.class),
        };
        if cle_icone != self.icone_cle {
            self.icone_cle = cle_icone;
            self.icone = match self.icone_cle.strip_prefix("jeu:") {
                Some(chemin) => lire_png(std::path::Path::new(chemin)),
                None => charger_icone(&self.win.desktop, &self.win.class, &self.win.caption),
            };
            self.dirty = true;
            println!(
                "ICONE {} ({})",
                if self.icone.is_some() { "trouvee" } else { "aucune" },
                self.icone_cle
            );
        }
    }

    /// Recale le défilement pour que la sélection soit toujours visible.
    /// Appelé avant le dessin (le canevas emprunte `self.px` : on ne peut plus
    /// toucher à `self` ensuite).
    ///
    /// Deux pages défilent : FENETRES (lignes de hauteur fixe) et REGLAGES,
    /// dont les lignes n'ont plus la même hauteur (curseurs 86 px, énumérations
    /// 46 px) — on cumule donc les hauteurs réelles, et on ne retire que les
    /// lignes entièrement sorties en haut.
    fn ajuster_defilement(&mut self) {
        if self.page.defilante() {
            self.fen_top = 0;
            let budget = self.liste_budget().max(46);
            let hauteurs: Vec<i32> = self.liste().iter().map(|e| e.hauteur()).collect();
            let mut top = self.reg_top.min(self.selected);
            loop {
                let mut y = 0;
                for h in &hauteurs[top..=self.selected.min(hauteurs.len() - 1)] {
                    y += *h;
                }
                if y <= budget || top >= self.selected {
                    break;
                }
                top += 1;
            }
            self.reg_top = top;
            return;
        }
        self.reg_top = 0;
        if self.page != Page::Fenetres {
            self.fen_top = 0;
            return;
        }
        let visibles = self.fen_visibles();
        if self.selected >= self.fen_top + visibles {
            self.fen_top = self.selected + 1 - visibles;
        }
        if self.selected < self.fen_top {
            self.fen_top = self.selected;
        }
    }

    /// Marqueur de sélection : un **trait d'accent vertical arrondi** en MODERNE
    /// (le chevron `>` fait très « terminal » à côté d'une police moderne),
    /// le chevron reste en RETRO où il est dans le langage du pixel art.
    fn marqueur(&self, cv: &mut Canvas, sx: i32, sy: i32, sh: i32, chevron_x: i32, y: i32, col: u32) {
        if self.style_idx == 1 {
            let bh = 20.min(sh - 10);
            cv.rrect(sx + 7, sy + (sh - bh) / 2, 4, bh, 2, self.th.accent);
        } else {
            cv.text(chevron_x, y, ">", 3, col);
        }
    }

    /// Nom du menu courant, **en bas** du panneau, centré : on sait où l'on est
    /// sans lire de raccourci (l'aide rappelle déjà les gâchettes).
    fn nom_menu(&self, cv: &mut Canvas, x_centre: i32, y: i32, x0: i32, x1: i32) {
        let nom = match self.page {
            Page::Accueil => "MENU",
            Page::Categorie(cat) => cat.nom(),
            Page::Applis => "APPLIS",
            Page::Fenetre => "FENETRE",
            Page::Fenetres => "FENETRES",
            Page::Manettes => "MANETTES",
            Page::Manette => "MANETTE",
            Page::Reseau => "OPTIONS RESEAU",
            Page::Audio => "OPTIONS AUDIO",
            Page::AudioAppli => "SORTIE",
        };
        let th = self.th;
        // titre **centré**, un filet qui s'efface de chaque côté : on lit la
        // page d'un coup d'œil, sans pastille ni carré (préféré à l'usage)
        let w = cv.largeur(nom, 3);
        cv.text(x_centre - w / 2, y + 3, nom, 3, th.accent);
        let (g, d) = (x_centre - w / 2 - 14, x_centre + w / 2 + 14);
        cv.filet_fondu_inv(x0, y + 17, g - x0, 0xbb, th.accent);
        cv.filet_fondu(d, y + 17, x1 - d, 0xbb, th.accent);
    }

    /// Largeur du rappel « confirmer » (deuxième appui), glyphe compris.
    fn hint_ok_largeur(&self, cv: &Canvas) -> i32 {
        if self.style_idx == 1 {
            cv.largeur("CONFIRMER", 2) + 28
        } else if self.pad_sony {
            20 + cv.largeur("CONFIRMER", 2)
        } else {
            cv.largeur("A: CONFIRMER", 2)
        }
    }

    /// Rappel de confirmation à droite d'une ligne armée : le **glyphe du
    /// bouton qui confirme** (croix PS / A Xbox) suivi de « CONFIRMER », au lieu
    /// d'un « ? » (demandé). En RETRO la police bitmap n'a pas de glyphe pour
    /// Xbox — on écrit `A:` — et Sony garde la croix dessinée.
    fn dessiner_hint_ok(&self, cv: &mut Canvas, x_droite: i32, y: i32, color: u32) {
        let w = self.hint_ok_largeur(cv);
        let x = x_droite - w;
        if self.style_idx == 1 {
            // centrage sur la ligne : la ligne écrit en échelle 3 (capitales de
            // y à y+20), donc le glyphe de 22 px va de y-1 à y+21 et le rappel
            // en échelle 2 (12 px) de y+4 à y+16 — même centre, y+10.
            if let Some(ic) = self.glyphe("a") {
                cv.icone(x, y - 1, 22, ic);
            }
            cv.text(x + 28, y + 4, "CONFIRMER", 2, color);
        } else if self.pad_sony {
            glyphe_croix(cv, x, y + 7, 10, color);
            cv.text(x + 19, y + 4, "CONFIRMER", 2, color);
        } else {
            cv.text(x, y + 4, "A: CONFIRMER", 2, color);
        }
    }

    /// Curseur intégré à la ligne : piste, graduations, position courante.
    /// `sur` : la ligne est sélectionnée — on prend les variantes contrastées
    /// du curseur (voir `curseur_*_sur`), sinon un curseur accent-sur-accent
    /// s'efface en BREEZE et une poignée blanche sur pastille l'était en DECK.
    /// Curseur « Plasma » : sillon arrondi continu, rempli jusqu'à la poignée,
    /// poignée ronde de 16 px à liseré. **Pas de graduations** (Plasma n'en a
    /// pas ; la valeur est écrite à droite de la ligne). Les centres restent
    /// une série unique, partagée par le sillon, le remplissage et la poignée.
    fn curseur_ligne(
        &self,
        cv: &mut Canvas,
        x: i32,
        y: i32,
        w: i32,
        n: usize,
        idx: usize,
        sur: bool,
    ) {
        let th = self.th;
        let (c_piste, c_plein, c_poignee, c_bord) = if sur {
            (
                th.curseur_piste_sur,
                th.curseur_plein_sur,
                th.curseur_poignee_sur,
                th.curseur_bord_sur,
            )
        } else {
            (th.piste, th.piste_plein, th.poignee, th.poignee_bord)
        };
        let n = n.max(2) as i32;
        const DIAM: i32 = 16;
        let pas = (w - DIAM).max(1) / (n - 1);
        let centre = |i: i32| x + DIAM / 2 + i * pas;
        let (c0, cn, pos) = (centre(0), centre(n - 1), centre(idx as i32));
        // sillon : 6 px de haut, bouts arrondis, centré sur la poignée
        let gy = y + DIAM / 2 - 3;
        cv.rrect(c0 - DIAM / 2, gy, cn - c0 + DIAM, 6, 3, c_piste);
        // portion remplie : du bout gauche au centre de la poignée
        cv.rrect(c0 - DIAM / 2, gy, pos - c0 + DIAM / 2, 6, 3, c_plein);
        // poignée : disque à liseré sombre (relief), centre = `centre(idx)`
        cv.rrect(pos - DIAM / 2, y, DIAM, DIAM, DIAM / 2, c_bord);
        cv.rrect(
            pos - DIAM / 2 + 2,
            y + 2,
            DIAM - 4,
            DIAM - 4,
            (DIAM - 4) / 2,
            c_poignee,
        );
    }

    /// Interrupteur à deux états, façon Plasma, posé au bord droit de la ligne
    /// (`PLEIN ECRAN`, `REPLAY`, `MODE SOURIS`). `grise` = refusé (replay
    /// pendant un enregistrement).
    fn interrupteur(&self, cv: &mut Canvas, x_droite: i32, y: i32, actif: bool, grise: bool) {
        let th = self.th;
        const L: i32 = 44;
        const H: i32 = 22;
        let fond = if actif && !grise { th.piste_plein } else { th.rail };
        let bouton = th.poignee;
        let x = x_droite - L;
        let yy = y + 1;
        cv.rrect(x, yy, L, H, H / 2, fond);
        let kx = if actif { x + L - H + 1 } else { x + 1 };
        cv.rrect(kx, yy + 1, H - 2, H - 2, (H - 2) / 2, th.poignee_bord);
        cv.rrect(kx + 2, yy + 3, H - 6, H - 6, (H - 6) / 2, bouton);
    }



    /// Dessine la liste de la page courante à partir de `y0`. Extrait du
    /// `draw()` pour pouvoir la dessiner **deux fois** pendant un changement de
    /// page (l'ancienne qui sort, la nouvelle qui entre) avec un décalage
    /// horizontal et une découpe : l'en-tête, lui, ne bouge pas.
    fn dessiner_liste(
        &self,
        cv: &mut Canvas,
        px0: i32,
        pad: i32,
        inner: i32,
        y0: i32,
        selected: usize,
    ) {
        let mut cv = cv;
        let th = self.th;
        let mut y = y0;
        // page fenêtres : fenêtre glissante, toutes ses lignes font 46 px
        let visibles = self.fen_visibles();
        // page RÉGLAGES : hauteur des lignes déjà sorties en haut. Le test de
        // fin de fenêtre doit s'en retirer — sinon, défilé, il compte deux fois
        // ces lignes et coupe la liste trop tôt (mesuré : les trois dernières
        // sections disparaissaient dès que la page défilait).
        let dessus: i32 = if self.page.defilante() {
            self.liste().iter().take(self.reg_top).map(|e| e.hauteur()).sum()
        } else {
            0
        };
        for (i, e) in self.liste().iter().enumerate() {
            if self.page == Page::Fenetres && i < self.fen_top {
                continue;
            }
            if self.page == Page::Fenetres && i >= self.fen_top + visibles {
                break;
            }
            // une ligne de réglage est plus haute : le curseur vit dessous
            // l'en-tête (Entree::Fenetre) est dessiné plus haut : hauteur nulle
            let h = e.hauteur();
            // page RÉGLAGES : fenêtre glissante (elle ne tient plus à l'écran
            // depuis l'ajout de la section CAPTURE)
            // Lignes sorties en haut : elles ne doivent PAS avancer `y`.
            // Les compter faisait démarrer la fenêtre visible à `y0 + dessus`
            // au lieu de `y0` (mesuré 21/11/2026 : la dernière ligne passait
            // sous l'aide et sous les pastilles, et le test de fin ne pouvait
            // plus se déclencher).
            if self.page.defilante() && i < self.reg_top {
                continue;
            }
            if self.page.defilante() && y - y0 + h > self.liste_budget() {
                break;
            }
            // l'en-tête a déjà son propre surlignage (hauteur nulle ici)
            if matches!(e, Entree::Fenetre) {
                y += h;
                continue;
            }
            let sel = i == selected;
            // surbrillance claire (Deck) : les tons de texte de la ligne
            // sélectionnée passent en version sombre, sinon illisibles
            let (cc_txt, cc_dim, cc_ok, cc_warn) = (
                th.sur(th.txt, sel),
                th.sur(th.dim, sel),
                th.sur(th.ok, sel),
                th.sur(th.warn, sel),
            );
            if sel {
                let (sx, sy, sw, sh) = (px0 + pad - 8, y - 10, inner + 16, h - 8);
                cv.rrect_v(sx, sy, sw, sh, th.rayon_sel, th.sel_haut, th.sel_bas);
                // barre d'accent par-dessus l'arrondi, sinon ses bouts sont
                // rognés avec les coins
                if th.barre > 0 {
                    cv.rect(sx, sy + 3, th.barre, sh - 6, th.accent);
                }
                self.marqueur(&mut cv, sx, sy, sh, px0 + pad + 1, y, cc_txt);
            }
            let color = if sel { cc_txt } else { cc_dim };
            match *e {
                // inatteignable : l'en-tête est sauté plus haut
                Entree::Fenetre => {}
                Entree::Action("ACTIVER LE REPLAY") | Entree::Action("ARRETER LE REPLAY") => {
                    // indépendant de l'enregistrement : l'interrupteur reste
                    // manipulable pendant une capture (c'est le seul chemin
                    // pour arrêter le buffer depuis le panneau).
                    cv.text_fit(px0 + pad + 36, y, e.nom(), 3, color, inner - 36 - 52);
                    self.interrupteur(
                        &mut cv,
                        px0 + pad + inner,
                        y,
                        self.replay_active,
                        false,
                    );
                }
                // sélecteur jeu ⇄ app : le libellé dit la CIBLE, pas le geste
                // (demandé le 29/11/2026) — long, il descend d'un cran plutôt
                // que d'être tronqué
                Entree::Basculer => {
                    // sans jeu, la cible est glauncher quand l'app a le focus,
                    // l'app sinon : le libellé ne promet jamais un jeu absent
                    // (01/12/2026, glauncher ajouté le 06/12/2026)
                    let libelle = libelle_bascule_pour(
                        self.bascule_sur_app,
                        self.bascule_jeu.is_some(),
                        self.bascule_launcher.is_some(),
                    );
                    let dispo = inner - 36;
                    let echelle = if cv.largeur(libelle, 3) > dispo { 2 } else { 3 };
                    cv.text_fit(px0 + pad + 36, y, libelle, echelle, color, dispo);
                }
                Entree::Action("SAUVER REPLAY") => {
                    let c_txt = if self.replay_active { color } else { cc_dim };
                    cv.text_fit(px0 + pad + 36, y, "SAUVER REPLAY", 3, c_txt, inner - 36 - 90);
                    if self.replay_active {
                        self.valeur_droite(
                            &mut cv, px0 + pad + inner, y,
                            &format!("{}s", REPR_OPTS[self.repr_idx].1), 2, cc_ok,
                        );
                    } else {
                        self.valeur_droite(&mut cv, px0 + pad + inner, y, "INACTIF", 2, cc_dim);
                    }
                }
                Entree::Action("PLEIN ECRAN") => {
                    cv.text_fit(px0 + pad + 36, y, "PLEIN ECRAN", 3, color, inner - 36 - 52);
                    self.interrupteur(&mut cv, px0 + pad + inner, y, self.win.fullscreen, false);
                }
                // catégorie : le libellé et un chevron au bord droit — il y a
                // un niveau de plus derrière, on le voit sans essayer
                Entree::SousMenu(titre, _) => {
                    let dispo = inner - 36 - 28;
                    cv.text_fit(px0 + pad + 36, y, titre, 3, color, dispo);
                    let w = cv.largeur(">", 3);
                    cv.text(px0 + pad + inner - w, y, ">", 3, cc_dim);
                }
                Entree::Action(
                    nom @ ("FERMER"
                    | "FERMER LE JEU"
                    | "FERMER L'APPLICATION"
                    | FORCER_FERMETURE
                    | "RELANCER LE JEU"),
                ) => {
                    let arme = self.arme.as_deref() == Some(nom);
                    let c = if arme { cc_warn } else { color };
                    let max = if arme {
                        inner - 36 - self.hint_ok_largeur(&cv) - 10
                    } else {
                        inner - 36
                    };
                    // libellé dynamique : l'application compagne nommée
                    // (FERMER YOUTUBE / FERMER GABLUE TV / FERMER JELLYFIN)
                    let libelle = match (nom, self.dispo().app_active) {
                        ("FERMER L'APPLICATION", Some(app)) => format!("FERMER {app}"),
                        _ => nom.to_string(),
                    };
                    cv.text_fit(px0 + pad + 36, y, &libelle, 3, c, max);
                    if arme {
                        self.dessiner_hint_ok(&mut cv, px0 + pad + inner, y, cc_warn);
                    }
                }
                Entree::FermerAppli => {
                    let arme = self.arme.as_deref() == Some(CLE_FERMER_APPLI);
                    let c = if arme { cc_warn } else { color };
                    let max = if arme {
                        inner - 36 - self.hint_ok_largeur(&cv) - 10
                    } else {
                        inner - 36
                    };
                    let libelle = match self.dispo().app_compagne {
                        Some(app) => format!("FERMER {app}"),
                        None => "FERMER L'APPLICATION".to_string(),
                    };
                    cv.text_fit(px0 + pad + 36, y, &libelle, 3, c, max);
                    if arme {
                        self.dessiner_hint_ok(&mut cv, px0 + pad + inner, y, cc_warn);
                    }
                }
                Entree::Action("MODE SOURIS") => {
                    cv.text_fit(px0 + pad + 36, y, "MODE SOURIS", 3, color, inner - 36 - 52);
                    self.interrupteur(&mut cv, px0 + pad + inner, y, self.mouse_active, false);
                }
                Entree::Action("VRR") => {
                    // VRR automatique sur les sorties capables (Adaptive Sync
                    // de KWin) : A bascule, l'interrupteur lit l'état réel
                    cv.text_fit(px0 + pad + 36, y, "VRR", 3, color, inner - 36 - 52);
                    self.interrupteur(&mut cv, px0 + pad + inner, y, self.vrr_on, false);
                }
                Entree::Action(nom) => {
                    // les lignes qui ouvrent une page (manettes, réseau) portent
                    // le même chevron que les catégories : on voit qu'il y a un
                    // niveau derrière
                    let sous_menu = matches!(
                        nom,
                        "MANETTES BLUETOOTH" | "OPTIONS AUDIO" | "OPTIONS RESEAU"
                    );
                    // l'entrée d'enregistrement n'a qu'un sens (le buffer de
                    // replay tourne à côté s'il est lancé : sa sauvegarde a sa
                    // propre ligne, plus haut)
                    let (label, c_txt) = if nom == "ENREGISTRER UNE VIDEO" && self.rec_active {
                        ("STOP ENREGISTRER", color)
                    } else {
                        (nom, color)
                    };
                    // place pour le compteur à droite pendant l'enregistrement
                    let mut max = if nom == "ENREGISTRER UNE VIDEO" && self.rec_active {
                        inner - 36 - 72
                    } else {
                        inner - 36
                    };
                    if sous_menu {
                        max -= 28;
                    }
                    // armé : rouge + « ? » (déco BT, redémarrer, éteindre)
                    let arme = self.arme.as_deref() == Some(nom);
                    let c_txt = if arme { cc_warn } else { c_txt };
                    let max = if arme {
                        (max - self.hint_ok_largeur(&cv) - 10).max(60)
                    } else {
                        max
                    };
                    cv.text_fit(px0 + pad + 36, y, label, 3, c_txt, max);
                    if sous_menu {
                        let w = cv.largeur(">", 3);
                        cv.text(px0 + pad + inner - w, y, ">", 3, cc_dim);
                    }
                    if arme {
                        self.dessiner_hint_ok(&mut cv, px0 + pad + inner, y, cc_warn);
                    }
                    if nom == "ENREGISTRER UNE VIDEO" && self.rec_active {
                        self.valeur_droite(
                            &mut cv,
                            px0 + pad + inner,
                            y,
                            &chrono(self.rec_secs),
                            2,
                            cc_warn,
                        );
                    }
                }
                Entree::VolumeJeu => self.ligne_flux(
                    &mut cv, px0, pad, inner, y, "VOLUME JEU", self.son_jeu.as_ref(), color, cc_warn, sel),
                Entree::VolumeApp => self.ligne_flux(
                    &mut cv, px0, pad, inner, y, "VOLUME APP", self.son_app.as_ref(), color, cc_warn, sel),
                Entree::Volume => {
                    let (v, vc) = if self.vol_mute {
                        ("MUET".to_string(), cc_warn)
                    } else {
                        (format!("{}%", self.vol), color)
                    };
                    cv.text_fit(px0 + pad + 36, y, "VOLUME GENERAL", 3, color, inner - 36);
                    // valeur au même corps que MANGOHUD / DURÉE / STYLE : à
                    // l'échelle 3 les nombres écrasaient les autres lignes
                    self.valeur_droite(&mut cv, px0 + pad + inner, y, &v, 2, vc);
                    self.curseur_ligne(&mut cv, px0 + pad + 36, y + 40, inner - 36, 21,
                                       (self.vol / 5) as usize, sel);
                }
                Entree::Appli(nom) => {
                    // armé : remplacer un frontend qui a un jeu à l'écran le
                    // tuerait, la ligne passe en rouge avec la confirmation
                    let arme = self.arme.as_deref() == Some(nom);
                    let color = if arme { cc_warn } else { color };
                    let cle = format!("{}|", desktop_appli(nom));
                    let mut dec = 0;
                    if let Some(Some(ic)) = self.icones.get(&cle) {
                        cv.icone(px0 + pad + 34, y - 6, 30, ic);
                        dec = 38;
                    }
                    let max = inner
                        - 36
                        - dec
                        - if arme { self.hint_ok_largeur(&cv) + 10 } else { 0 };
                    cv.text_fit(px0 + pad + 36 + dec, y, nom, 3, color, max);
                    if arme {
                        self.dessiner_hint_ok(&mut cv, px0 + pad + inner, y, cc_warn);
                    }
                }
                Entree::Autre(idx) => {
                    let (titre, actif, cle) = match self.fenetres.get(idx) {
                        Some(f) => (
                            f.titre().to_string(),
                            f.active,
                            format!("{}|{}", f.desktop, f.class),
                        ),
                        None => ("FENETRE DISPARUE".to_string(), false, String::new()),
                    };
                    // icône de la ligne (préchargée à l'ouverture de la liste)
                    let mut dec = 0;
                    if let Some(Some(ic)) = self.icones.get(&cle) {
                        cv.icone(px0 + pad + 34, y - 6, 30, ic);
                        dec = 38;
                    }
                    let max = inner - 36 - dec - if actif { 80 } else { 0 };
                    cv.text_fit(px0 + pad + 36 + dec, y, &titre, 3, color, max);
                    if actif {
                        self.valeur_droite(&mut cv, px0 + pad + inner, y, "ACTIVE", 2, cc_ok);
                    }
                }
                Entree::Duree => {
                    cv.text_fit(px0 + pad + 36, y, "DUREE REPLAY", 3, color, inner - 36);
                    self.valeur_droite(
                        &mut cv, px0 + pad + inner, y,
                        &format!("{}s", REPR_OPTS[self.repr_idx].1), 2, color,
                    );
                    self.curseur_ligne(&mut cv, px0 + pad + 36, y + 40, inner - 36,
                                       REPR_OPTS.len(), self.repr_idx, sel);
                }
                // séparateur de section : petit libellé, jamais sélectionné
                Entree::Titre(t) => {
                    cv.text_fit(px0 + pad + 36, y + 8, t, 2, cc_dim, inner - 36);
                }
                Entree::AudioSection(t) => {
                    self.section_audio(&mut cv, px0, pad, inner, y, t);
                }
                // état dynamique du scan Bluetooth manuel (menu bloqué)
                Entree::ScanEtat => {
                    let txt = self.scan_libelle();
                    cv.text_reduit(px0 + pad + 36, y + 4, &txt, 3, 2, color, inner - 36);
                }
                Entree::ScanTrouves => {
                    let txt = self.scan_trouves();
                    cv.text_fit(px0 + pad + 36, y + 4, &txt, 2, cc_dim, inner - 36);
                }
                Entree::ScanManettes => {
                    let label = libelle_scan_manettes(self.manettes_scan_en_cours);
                    cv.text_fit(px0 + pad + 36, y, label, 3, color, inner - 36);
                }
                Entree::ManettesRecherche => {
                    cv.text_fit(
                        px0 + pad + 36,
                        y + 4,
                        "RECHERCHE EN COURS...",
                        2,
                        cc_ok,
                        inner - 36,
                    );
                }
                Entree::ManettesMessage => {
                    if let Some((msg, erreur)) = &self.manettes_message {
                        let c = if *erreur { cc_warn } else { cc_ok };
                        cv.text_reduit(px0 + pad + 36, y + 4, msg, 2, 2, c, inner - 36);
                    }
                }
                Entree::ManettesVide => {
                    cv.text_fit(
                        px0 + pad + 36,
                        y + 4,
                        "AUCUNE MANETTE CONNUE",
                        2,
                        cc_dim,
                        inner - 36,
                    );
                }
                Entree::Manette(idx) => {
                    if let Some(a) = self.manettes_appareils.get(idx) {
                        let ttf = self.police.is_some();
                        // nom sur toute la largeur (les noms de manette sont
                        // longs) ; action courte à droite de la 2e ligne
                        let c_titre = if a.connecte { cc_ok } else { color };
                        cv.text_fit(px0 + pad + 36, y, &a.nom, 3, c_titre, inner - 36);
                        let occupe = self
                            .manettes_occupe
                            .as_ref()
                            .filter(|(m, _)| m == &a.mac);
                        let action = occupe.is_none().then(|| {
                            let act = gablue_pads::action_pour(a);
                            (act != gablue_pads::Action::Aucune).then(|| {
                                texte_dynamique(ttf, gablue_pads::libelle_action(act))
                            })
                        }).flatten();
                        // jauge de batterie à gauche du détail (largeur 24 + ergot)
                        let mut decal = 0;
                        if let Some(b) = batterie_visible(a) {
                            let c_fond = if sel { 0x30000000 } else { 0x30ffffff };
                            let c_fill = if b <= 20 { cc_warn } else { cc_ok };
                            cv.rrect(px0 + pad + 36, y + 36, 24, 10, 2, c_fond);
                            let largeur = ((24 * b as i32) / 100).max(2);
                            cv.rrect(px0 + pad + 36, y + 36, largeur, 10, 2, c_fill);
                            cv.rrect(px0 + pad + 61, y + 39, 3, 4, 1, c_fond);
                            decal = 36;
                        }
                        let w_action = action
                            .as_ref()
                            .map(|act| cv.largeur(act, 2) + 16)
                            .unwrap_or(0);
                        let max_detail = (inner - 36 - decal - w_action).max(80);
                        let (detail, c_detail) = if let Some((_, etape)) = occupe {
                            (etape.clone(), cc_ok)
                        } else {
                            let mut d = maj_ascii(etat_appareil(a));
                            if let Some(b) = batterie_visible(a) {
                                d.push_str(&format!(" - {b} %"));
                            }
                            (
                                d,
                                if a.connecte { cc_ok } else { cc_dim },
                            )
                        };
                        cv.text_fit(
                            px0 + pad + 36 + decal,
                            y + 34,
                            &detail,
                            2,
                            c_detail,
                            max_detail,
                        );
                        if let Some(act) = action {
                            let c_action = if sel { cc_txt } else { th.accent };
                            self.valeur_droite(
                                &mut cv,
                                px0 + pad + inner,
                                y + 34,
                                &act,
                                2,
                                c_action,
                            );
                        }
                    } else {
                        cv.text_fit(
                            px0 + pad + 36,
                            y,
                            "MANETTE DISPARUE",
                            3,
                            cc_warn,
                            inner - 36,
                        );
                    }
                }
                Entree::ManetteTitre => {
                    if let Some(a) = self.manette_courante() {
                        cv.text_reduit(px0 + pad + 36, y, &a.nom, 3, 2, color, inner - 36);
                        let mut d = maj_ascii(etat_appareil(a));
                        if let Some(b) = batterie_visible(a) {
                            d.push_str(&format!(" - BATTERIE {b}%"));
                        }
                        cv.text_fit(px0 + pad + 36, y + 34, &d, 2, cc_dim, inner - 36);
                    } else {
                        cv.text_fit(
                            px0 + pad + 36,
                            y,
                            "MANETTE DISPARUE",
                            3,
                            cc_warn,
                            inner - 36,
                        );
                    }
                }
                Entree::ManettePrimaire => {
                    let label = self
                        .manette_courante()
                        .map(|a| {
                            maj_ascii(gablue_pads::libelle_action(gablue_pads::action_pour(a)))
                        })
                        .unwrap_or_else(|| "AUCUNE ACTION".to_string());
                    let occupe = self.manette_courante().is_some_and(|a| {
                        self.manettes_occupe
                            .as_ref()
                            .is_some_and(|(m, _)| m == &a.mac)
                    });
                    let max = if occupe { inner - 36 - 90 } else { inner - 36 };
                    cv.text_fit(px0 + pad + 36, y, &label, 3, color, max);
                    if occupe {
                        self.valeur_droite(&mut cv, px0 + pad + inner, y, "EN COURS", 2, cc_ok);
                    }
                }
                Entree::ManetteOublier => {
                    let cle = format!(
                        "OUBLIER:{}",
                        self.manettes_mac.as_deref().unwrap_or("")
                    );
                    let arme = self.arme.as_deref() == Some(cle.as_str());
                    let c = if arme { cc_warn } else { color };
                    let max = if arme {
                        inner - 36 - self.hint_ok_largeur(&cv) - 10
                    } else {
                        inner - 36
                    };
                    cv.text_fit(px0 + pad + 36, y, "OUBLIER L'APPAIRAGE", 3, c, max);
                    if arme {
                        self.dessiner_hint_ok(&mut cv, px0 + pad + inner, y, cc_warn);
                    }
                }
                Entree::ScanReseau => {
                    let label = libelle_scan_reseau(self.reseau_lecture);
                    cv.text_fit(px0 + pad + 36, y, label, 3, color, inner - 36);
                }
                Entree::ReseauMessage => {
                    if let Some((msg, erreur)) = &self.reseau_message {
                        let c = if *erreur { cc_warn } else { cc_ok };
                        let txt = texte_dynamique(self.police.is_some(), msg);
                        cv.text_reduit(px0 + pad + 36, y + 4, &txt, 2, 2, c, inner - 36);
                    }
                }
                Entree::Filaire(idx) => {
                    if let Some(interface) = self
                        .reseau_instantane
                        .as_ref()
                        .and_then(|instantane| instantane.filaires.get(idx))
                    {
                        let ttf = self.police.is_some();
                        let occupe = self
                            .reseau_occupe
                            .as_ref()
                            .filter(|(cible, _)| cible == &interface.device);
                        // action courte et alignée à droite de la 1re ligne :
                        // elle ne se retrouve plus tronquée en bout de détail
                        let action = occupe.is_none().then(|| {
                            texte_dynamique(
                                ttf,
                                network::libelle_action_filaire(
                                    network::action_filaire(interface),
                                ),
                            )
                        });
                        let max_titre = match &action {
                            Some(a) => inner - 36 - cv.largeur(a, 2) - 16,
                            None => inner - 36,
                        };
                        let titre = texte_dynamique(ttf, &format!("Filaire {}", interface.device));
                        let c_titre = if interface.connecte { cc_ok } else { color };
                        cv.text_fit(px0 + pad + 36, y, &titre, 3, c_titre, max_titre.max(80));
                        if let Some(a) = action {
                            let c_action = if sel { cc_txt } else { th.accent };
                            self.valeur_droite(&mut cv, px0 + pad + inner, y + 4, &a, 2, c_action);
                        }
                        let (detail, c_detail) = if let Some((_, etape)) = occupe {
                            (texte_dynamique(ttf, etape), cc_ok)
                        } else if interface.connecte {
                            (
                                texte_dynamique(ttf, &format!("connecté - {}", interface.adresse())),
                                cc_ok,
                            )
                        } else {
                            (texte_dynamique(ttf, "déconnecté"), cc_dim)
                        };
                        cv.text_fit(px0 + pad + 36, y + 34, &detail, 2, c_detail, inner - 36);
                    } else {
                        cv.text_fit(
                            px0 + pad + 36,
                            y,
                            "INTERFACE DISPARUE",
                            3,
                            cc_warn,
                            inner - 36,
                        );
                    }
                }
                Entree::Wifi(idx) => {
                    if let Some(reseau) = self
                        .reseau_instantane
                        .as_ref()
                        .and_then(|instantane| instantane.reseaux.get(idx))
                    {
                        let ttf = self.police.is_some();
                        let occupe = self
                            .reseau_occupe
                            .as_ref()
                            .filter(|(cible, _)| cible == &reseau.ssid);
                        let action = occupe.is_none().then(|| {
                            texte_dynamique(
                                ttf,
                                network::libelle_action_wifi(network::action_wifi(reseau)),
                            )
                        });
                        let max_titre = match &action {
                            Some(a) => inner - 36 - cv.largeur(a, 2) - 16,
                            None => inner - 36,
                        };
                        let c_titre = if reseau.connecte { cc_ok } else { color };
                        cv.text_fit(
                            px0 + pad + 36,
                            y,
                            &reseau.ssid,
                            3,
                            c_titre,
                            max_titre.max(80),
                        );
                        if let Some(a) = action {
                            let c_action = if sel { cc_txt } else { th.accent };
                            self.valeur_droite(&mut cv, px0 + pad + inner, y + 4, &a, 2, c_action);
                        }
                        // jauge de signal à droite de la 2e ligne (4 barres)
                        let actives = ((reseau.signal as i32 * 4 + 50) / 100).clamp(1, 4);
                        let (c_barre, c_off) = if sel {
                            (cc_txt, 0x30000000)
                        } else {
                            (if reseau.connecte { cc_ok } else { th.dim }, 0x30ffffff)
                        };
                        let x_barres = px0 + pad + inner - 29;
                        for b in 0..4i32 {
                            let hb = 5 + b * 3;
                            let c = if b < actives { c_barre } else { c_off };
                            cv.rrect(x_barres + b * 8, y + 47 - hb, 5, hb, 1, c);
                        }
                        let (detail, c_detail) = if let Some((_, etape)) = occupe {
                            (texte_dynamique(ttf, etape), cc_ok)
                        } else {
                            let securite = if reseau.securite.is_empty()
                                || reseau.securite == "--"
                            {
                                "ouvert".to_string()
                            } else {
                                reseau.securite.replace(' ', "/")
                            };
                            let d = if reseau.connecte {
                                format!("connecté - {}% - {securite}", reseau.signal)
                            } else {
                                format!("{}% - {securite}", reseau.signal)
                            };
                            (
                                texte_dynamique(ttf, &d),
                                if reseau.connecte { cc_ok } else { cc_dim },
                            )
                        };
                        cv.text_fit(
                            px0 + pad + 36,
                            y + 34,
                            &detail,
                            2,
                            c_detail,
                            inner - 36 - 38,
                        );
                    } else {
                        cv.text_fit(
                            px0 + pad + 36,
                            y,
                            "RESEAU DISPARU",
                            3,
                            cc_warn,
                            inner - 36,
                        );
                    }
                }
                Entree::ReseauVide => {
                    let txt = match self.reseau_instantane.as_ref() {
                        Some(instantane)
                            if instantane.wifi.is_none() && instantane.filaires.is_empty() =>
                        {
                            "AUCUNE INTERFACE RESEAU"
                        }
                        _ => "AUCUN RESEAU WIFI",
                    };
                    cv.text_fit(px0 + pad + 36, y + 4, txt, 2, cc_dim, inner - 36);
                }
                Entree::AudioMessage => {
                    if let Some((msg, erreur)) = &self.audio_message {
                        let c = if *erreur { cc_warn } else { cc_ok };
                        let txt = texte_dynamique(self.police.is_some(), msg);
                        cv.rrect(px0 + pad + 2, y + 2, inner - 4, 32, 10, th.carte_icone);
                        cv.rrect(px0 + pad + 12, y + 15, 6, 6, 3, c);
                        cv.text_reduit_brut(px0 + pad + 26, y + 10, &txt, 2, 2, c, inner - 42);
                    }
                }
                Entree::AudioVide(label) => {
                    cv.text_fit(px0 + pad + 8, y + 4, label, 2, cc_dim, inner - 16);
                }
                Entree::AudioAppliTitre => {
                    let ttf = self.police.is_some();
                    let nom = texte_dynamique(
                        ttf,
                        self.audio_appli_nom.as_deref().unwrap_or("application"),
                    );
                    let (dest, c_dest) = match self
                        .audio_groupes
                        .iter()
                        .find(|g| Some(&g.nom) == self.audio_appli_nom.as_ref())
                    {
                        Some(groupe) => match groupe.sink {
                            Some(idx_sink) => {
                                let d = self
                                    .audio_instantane
                                    .as_ref()
                                    .and_then(|inst| {
                                        inst.sorties.iter().find(|s| s.index == idx_sink)
                                    })
                                    .map(|s| s.libelle())
                                    .unwrap_or_else(|| "sortie inconnue".to_string());
                                (format!("Sortie : {d}"), cc_dim)
                            }
                            None => ("Plusieurs sorties".to_string(), cc_dim),
                        },
                        None => ("Application disparue".to_string(), cc_warn),
                    };
                    let cx = px0 + pad - 8;
                    let cw = inner + 16;
                    cv.rrect(cx, y + 2, cw, 68, 16, th.carte_bord);
                    cv.rrect_v(cx + 1, y + 3, cw - 2, 66, 15, th.carte_haut, th.carte_bas);
                    self.tuile_audio(&mut cv, px0 + pad + 2, y + 18, GenreAudio::Appli, false);
                    let tx = px0 + pad + 46;
                    cv.text_reduit_brut(tx, y + 16, &nom, 3, 2, th.txt, inner - 42);
                    cv.text_fit_brut(
                        tx,
                        y + 42,
                        &texte_dynamique(ttf, &dest),
                        2,
                        c_dest,
                        inner - 42,
                    );
                }
                Entree::AudioSortie(idx) => {
                    if let Some(sortie) = self
                        .audio_instantane
                        .as_ref()
                        .and_then(|inst| inst.sorties.get(idx))
                    {
                        let inst = self.audio_instantane.as_ref().unwrap();
                        let dans_appli = self.page == Page::AudioAppli;
                        let actuelle = if dans_appli {
                            self.audio_groupes
                                .iter()
                                .find(|g| Some(&g.nom) == self.audio_appli_nom.as_ref())
                                .and_then(|g| g.sink)
                                == Some(sortie.index)
                        } else {
                            sortie.name == inst.sortie_defaut
                        };
                        let action = if actuelle {
                            (if dans_appli { "Actuelle" } else { "Défaut" }, true)
                        } else if dans_appli {
                            ("Choisir", false)
                        } else {
                            ("Définir", false)
                        };
                        let genre = if audio_est_manette(&[
                            &sortie.name,
                            &sortie.description,
                            &sortie.device,
                        ]) {
                            GenreAudio::Manette
                        } else if sortie.port_hdmi().is_some() {
                            GenreAudio::Hdmi
                        } else {
                            GenreAudio::Sortie
                        };
                        self.ligne_audio(
                            &mut cv,
                            px0,
                            pad,
                            inner,
                            y,
                            sel,
                            genre,
                            &sortie.libelle(),
                            &sortie.detail(),
                            actuelle,
                            Some(action),
                        );
                    } else {
                        cv.text_fit(
                            px0 + pad + 56,
                            y,
                            "SORTIE DISPARUE",
                            3,
                            cc_warn,
                            inner - 56,
                        );
                    }
                }
                Entree::AudioEntree(idx) => {
                    if let Some(entree) = self
                        .audio_instantane
                        .as_ref()
                        .and_then(|inst| inst.entrees.get(idx))
                    {
                        let inst = self.audio_instantane.as_ref().unwrap();
                        let defaut = entree.name == inst.entree_defaut;
                        let action = if defaut {
                            ("Défaut", true)
                        } else {
                            ("Définir", false)
                        };
                        let genre = if audio_est_manette(&[
                            &entree.name,
                            &entree.description,
                            &entree.device,
                        ]) {
                            GenreAudio::Manette
                        } else {
                            GenreAudio::Entree
                        };
                        self.ligne_audio(
                            &mut cv,
                            px0,
                            pad,
                            inner,
                            y,
                            sel,
                            genre,
                            &entree.libelle(),
                            &entree.detail(),
                            defaut,
                            Some(action),
                        );
                    } else {
                        cv.text_fit(
                            px0 + pad + 56,
                            y,
                            "ENTREE DISPARUE",
                            3,
                            cc_warn,
                            inner - 56,
                        );
                    }
                }
                Entree::AudioAppli(idx) => {
                    if let Some(groupe) = self.audio_groupes.get(idx) {
                        let ttf = self.police.is_some();
                        let action = self
                            .audio_instantane
                            .as_ref()
                            .is_some_and(|inst| !inst.sorties.is_empty())
                            .then_some(("Choisir", false));
                        let mut detail = match groupe.sink {
                            Some(idx_sink) => self
                                .audio_instantane
                                .as_ref()
                                .and_then(|inst| {
                                    inst.sorties.iter().find(|s| s.index == idx_sink)
                                })
                                .map(|s| format!("Vers {}", s.libelle()))
                                .unwrap_or_else(|| "Sortie inconnue".to_string()),
                            None => "Plusieurs sorties".to_string(),
                        };
                        if groupe.mute {
                            detail.push_str(" - muet");
                        }
                        let _ = ttf;
                        self.ligne_audio(
                            &mut cv,
                            px0,
                            pad,
                            inner,
                            y,
                            sel,
                            GenreAudio::Appli,
                            &groupe.nom,
                            &detail,
                            false,
                            action,
                        );
                    } else {
                        cv.text_fit(
                            px0 + pad + 56,
                            y,
                            "APPLICATION DISPARUE",
                            3,
                            cc_warn,
                            inner - 56,
                        );
                    }
                }
                Entree::Qualite => self.ligne_gradee(
                    &mut cv, px0, pad, inner, y, "QUALITE", color,
                    capture::libelle(&self.cap, "qualite", &capture::QUALITES),
                    capture::QUALITES.len(),
                    capture::idx(&self.cap, "qualite", &capture::QUALITES), sel),
                Entree::Codec => self.ligne_gradee(
                    &mut cv, px0, pad, inner, y, "CODEC", color,
                    capture::libelle(&self.cap, "codec", &capture::CODECS),
                    capture::CODECS.len(),
                    capture::idx(&self.cap, "codec", &capture::CODECS), sel),
                Entree::ShotFormat => self.ligne_gradee(
                    &mut cv, px0, pad, inner, y, "FORMAT PHOTO", color,
                    capture::libelle(&self.cap, "shot_format", &capture::SHOT_FORMATS),
                    capture::SHOT_FORMATS.len(),
                    capture::idx(&self.cap, "shot_format", &capture::SHOT_FORMATS), sel),
                Entree::ShotQualite => self.ligne_gradee(
                    &mut cv, px0, pad, inner, y, "QUALITE PHOTO", color,
                    capture::libelle(&self.cap, "shot_qualite", &capture::SHOT_QUALITES),
                    capture::SHOT_QUALITES.len(),
                    capture::idx(&self.cap, "shot_qualite", &capture::SHOT_QUALITES), sel),
                Entree::Reso => self.ligne_gradee(
                    &mut cv, px0, pad, inner, y, "RESOLUTION", color,
                    capture::libelle(&self.cap, "resolution", &capture::RESOS),
                    capture::RESOS.len(),
                    capture::idx(&self.cap, "resolution", &capture::RESOS), sel),
                Entree::FpsRec => self.ligne_gradee(
                    &mut cv, px0, pad, inner, y, "FPS", color,
                    capture::libelle(&self.cap, "fps", &capture::FPS),
                    capture::FPS.len(),
                    capture::idx(&self.cap, "fps", &capture::FPS), sel),
                Entree::Curseur => {
                    // un interrupteur, comme VRR / REPLAY AUTO / PRIORITÉ :
                    // deux états, et le libellé du cran actif reste lisible
                    // au-dessus du rail
                    cv.text_fit(px0 + pad + 36, y, "CURSEUR", 3, color, inner - 36 - 60);
                    self.interrupteur(
                        &mut cv, px0 + pad + inner, y,
                        capture::idx(&self.cap, "curseur", &capture::CURSEURS) == 1,
                        false);
                }
                Entree::AutoReplay => {
                    cv.text_fit(px0 + pad + 36, y, "REPLAY AUTOMATIQUE", 3, color, inner - 36 - 60);
                    self.interrupteur(&mut cv, px0 + pad + inner, y, self.auto_replay(), false);
                }
                Entree::Fps => {
                    // limite MangoHud : « MAX » la distingue de la cadence
                    // d'enregistrement (section CAPTURE), qui s'appelle FPS
                    cv.text_fit(px0 + pad + 36, y, "FPS MAX", 3, color, inner - 36);
                    // La valeur réelle passe avant le cran : le curseur se pose
                    // sur le cran le plus proche, le chiffre dit la vérité.
                    let txt;
                    let v = match self.fps_reel {
                        Some(f) => {
                            txt = f.to_string();
                            &txt
                        }
                        None => {
                            let v = FPS_OPTS[self.fps_idx].0;
                            if v == "SANS LIMITE" { "INF" } else { v }
                        }
                    };
                    self.valeur_droite(&mut cv, px0 + pad + inner, y, v, 2, color);
                    self.curseur_ligne(&mut cv, px0 + pad + 36, y + 40, inner - 36,
                                       FPS_OPTS.len(), self.fps_idx, sel);
                }
                Entree::Mango => {
                    cv.text_fit(px0 + pad + 36, y, "MANGOHUD", 3, color, inner - 36);
                    self.valeur_droite(&mut cv, px0 + pad + inner, y, MH_OPTS[self.mh_idx].0, 2, color);
                    self.curseur_ligne(&mut cv, px0 + pad + 36, y + 40, inner - 36,
                                       MH_OPTS.len(), self.mh_idx, sel);
                }
                Entree::Style => {
                    // le nom du style est DANS le libellé ; l'interrupteur dit
                    // le même état d'un coup d'œil (ON = moderne)
                    let label = if self.style_idx == 1 {
                        "STYLE MODERNE"
                    } else {
                        "STYLE RETRO"
                    };
                    cv.text_fit(px0 + pad + 36, y, label, 3, color, inner - 36 - 52);
                    self.interrupteur(
                        &mut cv,
                        px0 + pad + inner,
                        y,
                        self.style_idx == 1,
                        false,
                    );
                }
                Entree::Booster => {
                    // « optimiser au premier plan » : l'interrupteur lit l'état
                    // écrit dans kcgroupsrc (absent = activé), pas un cache
                    cv.text_fit(
                        px0 + pad + 36,
                        y,
                        "PRIORITE ACTIVE",
                        3,
                        color,
                        inner - 36 - 52,
                    );
                    self.interrupteur(&mut cv, px0 + pad + inner, y, self.booster_on, false);
                }
            }
            y += h;
        }

        // Indicateur de défilement : la page RÉGLAGES ne tient plus à l'écran
        // (section CAPTURE). Un rail fin au bord droit et un curseur de la
        // taille de la fenêtre visible : on sait qu'il y a une suite, et où
        // l'on est. Muet quand tout tient.
        if self.page.defilante() {
            let hauteurs: Vec<i32> = self.liste().iter().map(|e| e.hauteur()).collect();
            let total: i32 = hauteurs.iter().sum();
            let budget = self.liste_budget().max(46);
            if total > budget + 4 {
                // 12 px : la surbrillance de sélection s'arrête à `+8`
                // (inner + 16 depuis pad - 8), la barre ne doit pas la toucher
                let x = px0 + pad + inner + 12;
                let piste = budget - 12;
                let hh = (piste * budget / total).max(22).min(piste);
                let course = (piste - hh).max(1);
                let pos = (course as f32 * dessus as f32 / (total - budget).max(1) as f32) as i32;
                cv.rrect(x, y0 + 6, 3, piste, 1, 0x30ffffff);
                cv.rrect(x, y0 + 6 + pos.clamp(0, course), 3, hh, 1, th.accent);
            }
        }
    }

    fn draw(&mut self) {
        // glyphes : une seule fois, quand MODERNE est réellement affiché
        if self.style_idx == 1 && self.glyphes.is_empty() {
            self.glyphes = charger_glyphes(self.pad_sony);
            println!("GLYPHES {} ({})", self.glyphes.len(), if self.pad_sony { "ps" } else { "xbox" });
        }
        if !self.configured || self.buffers.is_empty() {
            return;
        }
        self.ajuster_defilement();
        // aucun buffer libre = le compositeur affiche encore les deux :
        // on ne touche à rien (cause du scintillement précédent)
        let Some(idx) = self.free.pop() else { return };
        let (w, h) = self.size;
        let buf = &self.buffers[idx];

        let pixels =
            unsafe { std::slice::from_raw_parts_mut(buf.ptr as *mut u32, buf.len / 4) };
        let mut cv = Canvas {
            px: pixels,
            w: w as usize,
            h: h as usize,
            police: self.police.as_ref(),
            ox: 0,
            clip: None,
        };
        // le panneau glisse en décalant le dessin : la zone qu'il quitte doit
        // être transparente, sinon on voit le contenu de l'autre buffer
        cv.px.fill(0);
        let th = self.th;
        if self.attente {
            // Overlay d'attente du mode jeu : carte discrète en bas de l'écran,
            // aucun voile plein écran, aucune interaction (région d'entrée vide).
            let pw = 640.min(w - 80).max(280);
            let ph = 156;
            let px0 = (w - pw) / 2;
            let py0 = h - ph - 56;
            cv.rect_v(px0, py0, pw, ph, th.fond_haut, th.fond_bas);
            cv.rect(px0, py0, pw, 1, th.edge);
            cv.rect(px0, py0 + ph - 1, pw, 1, th.edge);
            cv.rect(px0, py0, 1, ph, th.edge);
            cv.rect(px0 + pw - 1, py0, 1, ph, th.edge);
            if th.barre_haut > 0 {
                cv.rect(px0 + 1, py0 + 1, pw - 2, th.barre_haut, th.accent);
            }
            cv.coins_fond(px0, py0, pw, ph, th.rayon, 0);
            let etat = self.scan_etat.clone().unwrap_or_default();
            let l1 = btscan::libelle_etat(&etat);
            let l2 = btscan::libelle_trouves(Some(&etat));
            let l3 = if etat.phase == btscan::Phase::Connecte {
                "LA MANETTE EST PRETE"
            } else {
                "METTEZ LA MANETTE EN MODE APPAIRAGE"
            };
            cv.text_reduit(px0 + 24, py0 + 30, &l1, 3, 2, th.txt, pw - 48);
            let l2w = cv.largeur(&l2, 2);
            cv.text(px0 + (pw - l2w) / 2, py0 + 78, &l2, 2, th.dim);
            let l3w = cv.largeur(l3, 2);
            cv.text(px0 + (pw - l3w) / 2, py0 + 108, l3, 2, th.dim);
            if let Some(surface) = &self.wl_surface {
                surface.attach(Some(&buf.buffer), 0, 0);
                surface.damage_buffer(0, 0, w, h);
                surface.commit();
            }
            self.dirty = false;
            return;
        }
        let (px0, py0, pw, ph) = if self.side {
            // panneau ancré au bord : la surface EST le panneau
            (self.off, 0, w, h)
        } else {
            cv.rect(0, 0, w, h, th.shade);
            // menu système (Home maintenu) : petit cadre au centre ; sinon
            // panneau de réglages
            let pw = if self.console {
                520.min(w - 80)
            } else {
                760.min(w - 80)
            };
            let ph = self.hauteur_cadre();
            ((w - pw) / 2, (h - ph) / 2, pw, ph)
        };
        // Sous le cadre : le voile en plein écran (menu système) ou rien du
        // tout (panneau latéral, où la surface EST le panneau). Les coins
        // arrondis doivent retrouver ce fond, pas devenir transparents.
        let dessous = if self.side { 0 } else { th.shade };
        // Ombre portée : **panneau latéral seulement**. Dans le menu système le
        // cadre est posé sur un voile translucide, et l'ombre translucide y
        // dessinerait un liseré d'une autre couleur en bas et à droite.
        if th.ombre != 0 && self.side {
            cv.rect(px0 + 6, py0 + 8, pw, ph, th.ombre);
            cv.coins_fond(px0 + 6, py0 + 8, pw, ph, th.rayon + 2, dessous);
        }
        // fond en dégradé + liseré fin : le cadre reste discret, c'est la
        // barre d'accent en haut qui donne le repère
        cv.rect_v(px0, py0, pw, ph, th.fond_haut, th.fond_bas);
        cv.rect(px0, py0, pw, 1, th.edge);
        cv.rect(px0, py0 + ph - 1, pw, 1, th.edge);
        cv.rect(px0, py0, 1, ph, th.edge);
        cv.rect(px0 + pw - 1, py0, 1, ph, th.edge);
        if th.barre_haut > 0 {
            cv.rect(px0 + 1, py0 + 1, pw - 2, th.barre_haut, th.accent);
        }
        cv.coins_fond(px0, py0, pw, ph, th.rayon, dessous);

        let pad = 26;
        let inner = pw - 2 * pad;
        // aucun titre : le menu système n'affiche que ses lignes, le panneau
        // latéral garde seulement l'indicateur de page

        // Logo du jeu lancé par glauncher, AU-DESSUS de l'en-tête de fenêtre.
        // Affiché seulement quand l'overlay l'a réellement chargé (le launcher
        // ne publie le chemin que pour un visuel présent dans son cache) et que
        // la page a la place : il décale alors l'en-tête, le titre et la liste.
        let dh = self.decalage_logo();
        if dh > 0 {
            let (lw, lh) = self.logo_taille(inner);
            if let Some(ic) = &self.logo {
                // même air au-dessus qu'en dessous (l'en-tête commence à
                // `dh + 50`, soit `MARGE + logo + MARGE`)
                cv.image(px0 + (pw - lw) / 2, py0 + LOGO_MARGE, lw, lh, ic);
            }
        }
        let haut = py0 + dh;

        // fenêtre/game actif : ce sur quoi « plein écran » et « tuer » agissent
        // (l'en-tête est lui-même une entrée : A ouvre la liste des fenêtres)
        if !self.console {
            let entete_sel = matches!(self.liste().get(self.selected), Some(Entree::Fenetre));
            // même surbrillance que les lignes, même règle de lisibilité
            let (c_cap, c_cls) = (th.sur(th.txt, entete_sel), th.sur(th.dim, entete_sel));
            if entete_sel {
                let (sx, sy, sw, sh) = (px0 + pad - 8, haut + 50, inner + 16, 64);
                cv.rrect_v(sx, sy, sw, sh, th.rayon_sel, th.sel_haut, th.sel_bas);
                if th.barre > 0 {
                    cv.rect(sx, sy + 3, th.barre, sh - 6, th.accent);
                }
            }
            let (cap, cls) = if let Some(jeu) = self.jeu_actif().filter(|jeu| !jeu.nom.is_empty()) {
                // le paquet publié nomme la fenêtre : sa classe d'appli
                // (souvent `steam_proton` pour un jeu Wine, ou le nom du
                // binaire) n'apprend rien, donc pas de 2e ligne
                (jeu.nom.clone(), String::new())
            } else if !self.a_fenetre() {
                ("AUCUNE FENETRE".to_string(), String::new())
            } else if self.win.caption.is_empty() {
                // fenêtre sans titre : sa classe est la seule identité
                (self.win.class.clone(), String::new())
            } else {
                (self.win.caption.clone(), self.win.class.clone())
            };
            let decal = if let Some(ic) = &self.icone {
                cv.icone(px0 + pad, haut + 56, 34, ic);
                44
            } else {
                0
            };
            // légende : elle rétrécit (3 → 2) plutôt que d'être coupée — un nom
            // de paquet long ne tient pas à l'échelle 3
            cv.text_reduit(px0 + pad + decal, haut + 62, &cap, 3, 2, c_cap, inner - decal);
            if !cls.is_empty() {
                // classe de l'appli : sa propre ligne, détachée du nom (elle le
                // collait au bord de la pastille en MODERNE)
                cv.text_fit(px0 + pad + decal, haut + 94, &cls, 2, c_cls, inner - decal);
            }
        }

        // nom du menu courant, juste SOUS le nom de la fenêtre active
        if !self.console {
            self.nom_menu(
                &mut cv,
                px0 + pw / 2,
                haut + 134,
                px0 + pad,
                px0 + pad + inner,
            );
        }

        // 146 et non 124 : l'en-tête (nom + classe) garde une vraie respiration
        // avant le premier choix, sinon on ne distingue pas « la fenêtre » des
        // actions (constaté à l'usage)
        let y_liste = if self.console {
            py0 + 62
        } else {
            haut + 180
        };
        // Changement de page : le contenu glisse horizontalement (l'ancienne
        // sort, la nouvelle entre), l'en-tête de fenêtre ne bouge pas.
        if let Some((ancienne, nouvelle, t0, sens)) = self.pdep {
            let t = (t0.elapsed().as_secs_f32() / 0.18).min(1.0);
            let e = 1.0 - (1.0 - t).powi(3);
            let largeur = (inner + 40) as f32;
            let decoupe = (
                px0 + pad - 8,
                y_liste - 16,
                px0 + pad + inner + 8,
                py0 + ph - 100,
            );
            cv.clip = Some(decoupe);
            self.page = ancienne;
            cv.ox = -(sens as f32 * e * largeur) as i32;
            self.dessiner_liste(&mut cv, px0, pad, inner, y_liste, usize::MAX);
            self.page = nouvelle;
            cv.ox = (sens as f32 * (1.0 - e) * largeur) as i32;
            self.dessiner_liste(&mut cv, px0, pad, inner, y_liste, self.selected);
            cv.ox = 0;
            cv.clip = None;
            self.page = nouvelle;
        } else {
            self.dessiner_liste(&mut cv, px0, pad, inner, y_liste, self.selected);
        }

        // suivi de page : entre la liste et l'aide du bas
        if !self.console {
            self.points_pages(&mut cv, px0 + pw / 2, py0 + ph - 54);
        }

        // bas du panneau : juste les commandes, pas de journal technique
        // le pied laisse la place à la barre des tâches (panneau plein écran) ;
        // dans le menu système le cadre est court, l'aide reste près du bas
        let sy = py0 + ph - if self.console { 74 } else { 114 };
        // MODERNE : vrais glyphes de manette (Xelu), deux lignes courtes —
        // une ligne unique avec cinq glyphes serait illisible à cette largeur.
        if self.style_idx == 1 && !self.glyphes.is_empty() {
            if self.console {
                // menu système : l'aide est centrée dans le cadre (plus joli
                // qu'alignée à gauche sous un menu qui l'est aussi)
                let items: &[(&str, &str)] =
                    &[("dpad", "NAVIGUER"), ("a", "VALIDER"), ("b", "FERMER")];
                let w = self.aide_largeur(&cv, items);
                self.aide_ligne(&mut cv, px0 + (pw - w) / 2, sy + 10, items, th.dim);
            } else {
                self.aide_ligne(
                    &mut cv,
                    px0 + pad,
                    sy,
                    &[
                        ("dpad", "NAVIGUER"),
                        ("l1|r1", "MENU"),
                        ("l2|r2", "FENETRE"),
                    ],
                    th.dim,
                );
                self.aide_ligne(
                    &mut cv,
                    px0 + pad,
                    sy + 28,
                    &[("a", "VALIDER"), ("b", "FERMER")],
                    th.dim,
                );
            }
        } else {
            // bitmap : 12 px par caractère, 428 px utiles → 35 caractères
            // maximum. Une seule ligne pour tout dépassait et se faisait
            // tronquer (« ... MENU . », constaté) : trois lignes courtes.
            let aide = if self.console {
                "DPAD: NAVIGUER  A: VALIDER  B: FERMER"
            } else {
                "DPAD/STICK: NAVIGUER"
            };
            let x_aide = if self.console {
                // menu système : aide centrée (le cadre n'a rien à gauche)
                px0 + (pw - cv.largeur(aide, 2)) / 2
            } else {
                px0 + pad
            };
            cv.text_fit(x_aide, sy, aide, 2, th.dim, inner);
            if self.console {
                // une seule ligne d'aide en console (déjà écrite au-dessus)
            } else {
                cv.text_fit(
                    px0 + pad,
                    sy + 22,
                    "L1/R1: MENU   L2/R2: FENETRE",
                    2,
                    th.dim,
                    inner,
                );
                if self.pad_sony {
                    // manette Sony : croix = valider, rond = fermer
                    glyphe_croix(&mut cv, px0 + pad, sy + 46, 11, th.dim);
                    cv.text_fit(px0 + pad + 20, sy + 44, "VALIDER", 2, th.dim, inner - 20);
                    glyphe_rond(&mut cv, px0 + pad + 124, sy + 46, 6, th.dim);
                    cv.text_fit(px0 + pad + 148, sy + 44, "FERMER", 2, th.dim, inner - 148);
                } else {
                    cv.text_fit(
                        px0 + pad,
                        sy + 44,
                        "A: VALIDER   B: FERMER",
                        2,
                        th.dim,
                        inner,
                    );
                }
            }
        }

        // fondu : opacité courante appliquée à tout le tampon — menu système,
        // et aussi entrée du panneau latéral (il glisse **et** remonte : c'est
        // ce qui masque l'animation d'ouverture de KWin). Le panneau n'était
        // pas concerné tant qu'il ne fondait pas ; la garde `!self.side` faisait
        // donc un fondu fantôme.
        cv.appliquer_opacite(self.opacite);

        if let Some(surface) = &self.wl_surface {
            surface.attach(Some(&buf.buffer), 0, 0);
            surface.damage_buffer(0, 0, w, h);
            surface.commit();
        }
        self.dirty = false;
    }
}

/* ============================ dispatch wayland ============================ */

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(
        _: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        // Écran branché à chaud : on le lie pour apprendre son nom, sinon le
        // panneau ne pourrait pas y aller avant un redémarrage de l'overlay.
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            if interface == "wl_output" {
                let _: wl_output::WlOutput = registry.bind(name, version.min(4), qh, ());
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for App {
    fn event(
        state: &mut Self,
        output: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // v4 : le nom est celui que KWin rend par D-Bus (`activeOutputName`)
        if let wl_output::Event::Name { name: nom } = event {
            state.sorties.insert(nom, output.clone());
        }
    }
}

/// Lie toutes les sorties déjà annoncées par le compositeur. Leur **nom**
/// n'arrive qu'après un aller-retour (événement `wl_output.name`) : à appeler
/// avant toute création de surface, qui est liée à un écran.
fn lier_sorties(globals: &GlobalList, qh: &QueueHandle<App>) {
    globals.contents().with_list(|liste| {
        for g in liste {
            if g.interface == "wl_output" {
                let _: wl_output::WlOutput =
                    globals.registry().bind(g.name, g.version.min(4), qh, ());
            }
        }
    });
}

macro_rules! ignore_events {
    ($($proxy:ty),* $(,)?) => {$(
        impl Dispatch<$proxy, ()> for App {
            fn event(
                _: &mut Self,
                _: &$proxy,
                _: <$proxy as wayland_client::Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}

ignore_events!(
    wl_compositor::WlCompositor,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
    wl_region::WlRegion,
    wl_callback::WlCallback,
    wl_seat::WlSeat,
    zwlr_layer_shell_v1::ZwlrLayerShellV1,
);

impl Dispatch<wl_buffer::WlBuffer, usize> for App {
    fn event(
        state: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        data: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            // buffer de nouveau libre pour le prochain dessin
            state.free.push(*data);
            if state.dirty {
                state.draw();
            }
        }
    }
}

/// Objets wayland du **clavier virtuel** : une seconde surface overlay, avec
/// ses propres tampons, distincte de celle du panneau — les données typées
/// permettent de distinguer les deux dans les `Dispatch`.
struct KbdSurf;

struct KbdBuf(usize);

impl Dispatch<wl_surface::WlSurface, KbdSurf> for App {
    fn event(
        _: &mut Self,
        _: &wl_surface::WlSurface,
        _: wl_surface::Event,
        _: &KbdSurf,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, KbdSurf> for App {
    fn event(
        state: &mut Self,
        layer: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &KbdSurf,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer.ack_configure(serial);
                let taille = (width as i32, height as i32);
                if taille.0 <= 0 || taille.1 <= 0 {
                    return;
                }
                if state.kbd_ecran == (0, 0) {
                    // phase 1 : sonde plein écran -> taille logique de l'écran
                    state.kbd_ecran = taille;
                    state.pret_clavier();
                    state.reduire_surface_clavier();
                    return;
                }
                // phase 2 : la surface a la taille du panneau
                if taille != state.kbd_size || state.kbd_buffers.is_empty() {
                    state.kbd_size = taille;
                    state.alloc_kbd_buffers();
                }
                if !state.kbd_configured {
                    state.kbd_configured = true;
                } else if let Some(c) = &mut state.clavier {
                    // écran redimensionné : on borne la position
                    c.ecran(state.kbd_ecran);
                }
                state.kbd_dirty = true;
            }
            zwlr_layer_surface_v1::Event::Closed => state.fermer_clavier(),
            _ => {}
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, KbdBuf> for App {
    fn event(
        state: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        data: &KbdBuf,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            state.kbd_free.push(data.0);
            if state.kbd_dirty {
                state.draw_clavier();
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Key {
            key,
            state: wayland_client::WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } = event
        {
            // codes evdev bruts : 1 = Echap, 103/108 = haut/bas, 28 = Entrée
            match key {
                1 => {
                    println!("CLOSE (clavier)");
                    state.request_close();
                }
                103 => state.apply(Action::Up),
                108 => state.apply(Action::Down),
                28 => state.apply(Action::Accept),
                _ => {}
            }
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for App {
    fn event(
        state: &mut Self,
        layer: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer.ack_configure(serial);
                let new_size = (width as i32, height as i32);
                if new_size != state.size || state.buffers.is_empty() {
                    state.size = new_size;
                    state.alloc_buffers();
                }
                state.configured = true;
                state.dirty = true;
            }
            zwlr_layer_surface_v1::Event::Closed => state.running = false,
            // pas d'animation sur fermeture imposée par le compositeur
            _ => {}
        }
    }
}

/* ============================ utilitaires ============================ */

fn find_pad_event() -> Option<String> {
    let dir = std::fs::read_dir("/sys/class/input").ok()?;
    for e in dir.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("input") {
            continue;
        }
        let path = format!("/sys/class/input/{name}");
        let devname = std::fs::read_to_string(format!("{path}/name")).unwrap_or_default();
        let lower = devname.trim().to_lowercase();
        // la DS4 expose aussi "Wireless Controller Touchpad"/"Motion Sensors" :
        // ce sont d'autres nodes input, sans BTN_MODE ni grab utile
        if ["touchpad", "touch pad", "sensors", "motion"]
            .iter()
            .any(|k| lower.contains(k))
        {
            continue;
        }
        let is_pad = ["wireless controller", "dualsense", "dualshock", "gamepad", "xbox"]
            .iter()
            .any(|k| lower.contains(k));
        if !is_pad {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(&path) {
            for f in entries.flatten() {
                let n = f.file_name().to_string_lossy().to_string();
                if n.starts_with("event") {
                    return Some(format!("/dev/input/{n}"));
                }
            }
        }
    }
    None
}

/// Uniq (MAC / serial) du périphérique derrière un node evdev.
fn pad_uniq(evdev: &str) -> Option<String> {
    let base = std::path::Path::new(evdev).file_name()?.to_string_lossy().to_string();
    let u = std::fs::read_to_string(format!("/sys/class/input/{base}/device/uniq")).ok()?;
    let u = u.trim().to_string();
    if u.is_empty() {
        None
    } else {
        Some(u)
    }
}

/// Node hidraw de la MÊME manette (même HID_UNIQ), s'il existe.
/// MAC si la manette est connectée en **Bluetooth**, None sinon (USB, filaire,
/// ou manette virtuelle). Un périphérique HID Bluetooth vit sous uhid ; c'est
/// la même règle que `padnodes.sh` (transport=bt).
/// Manette Sony ? (c'est le couple croix/rond qu'on veut afficher, pas A/B)
fn pad_est_sony(evdev: &str) -> bool {
    let Some(base) = std::path::Path::new(evdev).file_name() else { return false };
    let chemin = format!("/sys/class/input/{}/device/id/vendor", base.to_string_lossy());
    std::fs::read_to_string(chemin)
        .map(|v| v.trim().eq_ignore_ascii_case("054c"))
        .unwrap_or(false)
}

fn pad_bt_mac(evdev: &str) -> Option<String> {
    let base = std::path::Path::new(evdev).file_name()?.to_string_lossy().to_string();
    let dev = std::fs::canonicalize(format!("/sys/class/input/{base}/device")).ok()?;
    let chemin = dev.to_string_lossy();
    if chemin.contains("/virtual/misc/uhid/") {
        // uniq peut être vide sur certains firmwares : on garde la manette
        // « Bluetooth » sans adresse, la déconnexion dira pourquoi.
        Some(pad_uniq(evdev).unwrap_or_default())
    } else {
        None
    }
}

/// Déconnexion de la manette Bluetooth (bluetoothctl, sans root).
///
/// **Détaché, jamais attendu** : `bluetoothctl disconnect` met jusqu'à une
/// seconde (voire plus) à rendre la main, et l'ancien `.output()` bloquait le
/// panneau — le menu restait affiché jusqu'à la disparition effective de la
/// manette (constaté 22/11/2026). Le menu se retire d'abord, la commande vit
/// sa vie.
fn bluetooth_disconnect(mac: &str) -> String {
    if mac.is_empty() {
        return "BT: ADRESSE INCONNUE".to_string();
    }
    let outil = std::env::var("BLUETOOTHCTL").unwrap_or_else(|_| "/usr/bin/bluetoothctl".to_string());
    if !std::path::Path::new(&outil).exists() {
        return "BT: BLUETOOTHCTL ABSENT".to_string();
    }
    match std::process::Command::new(&outil)
        .args(["disconnect", mac])
        .spawn()
    {
        Ok(_) => format!("BT: DECONNEXION {mac}"),
        Err(e) => format!("BT KO: {e}"),
    }
}

fn hidraw_for_uniq(uniq: &str) -> Option<String> {
    let want = format!("HID_UNIQ={uniq}");
    for e in std::fs::read_dir("/sys/class/hidraw").ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let uevent =
            std::fs::read_to_string(format!("/sys/class/hidraw/{name}/device/uevent")).ok()?;
        if uevent.lines().any(|l| l == want) {
            return Some(format!("/dev/{name}"));
        }
    }
    None
}

static ARRET_DEMANDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn sur_signal(_sig: libc::c_int) {
    ARRET_DEMANDE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Lance `$<var> <arg>` (script du banc) et renvoie sa première ligne de sortie,
/// ou un message honnête si la variable n'est pas configurée.
fn run_script_args(var: &str, args: &[&str]) -> String {
    match std::env::var(var) {
        Ok(p) if std::path::Path::new(&p).exists() => {
            match std::process::Command::new(&p).args(args).output() {
                Ok(o) => {
                    let s = String::from_utf8_lossy(&o.stdout);
                    let l = s.lines().next().unwrap_or("").trim().to_string();
                    if l.is_empty() {
                        format!("{var}: OK")
                    } else {
                        l
                    }
                }
                Err(e) => format!("{var} KO: {e}"),
            }
        }
        _ => format!("{var} NON CONFIGURE"),
    }
}

/// Croix PlayStation (valider) : deux diagonales, dessinées à la main — la
/// police bitmap n'a ni ✕ ni ○.
fn glyphe_croix(cv: &mut Canvas, x: i32, y: i32, s: i32, color: u32) {
    for i in 0..=s {
        cv.rect(x + i, y + i, 2, 2, color);
        cv.rect(x + s - i, y + i, 2, 2, color);
    }
}

/// Rond PlayStation (fermer).
fn glyphe_rond(cv: &mut Canvas, x: i32, y: i32, r: i32, color: u32) {
    let n = 40;
    for i in 0..n {
        let a = i as f32 * std::f32::consts::TAU / n as f32;
        let px = x + r + (r as f32 * a.cos()) as i32;
        let py = y + r + (r as f32 * a.sin()) as i32;
        cv.rect(px, py, 2, 2, color);
    }
}

/// Lance un script exporté par `run-gpad.sh` sans attendre sa fin.
fn lancer_script(var: &str, args: &[&str]) {
    lancer_script_env(var, args, &[]);
}

/// Idem, avec des variables d'environnement pour ce seul appel.
fn lancer_script_env(var: &str, args: &[&str], envs: &[(&str, &str)]) {
    let Ok(p) = std::env::var(var) else {
        println!("{var} NON CONFIGURE");
        return;
    };
    if !std::path::Path::new(&p).exists() {
        println!("{var} ABSENT ({p})");
        return;
    }
    let mut cmd = String::new();
    for (k, v) in envs {
        cmd.push_str(&format!("{k}={v} "));
    }
    cmd.push_str(&format!("'{p}'"));
    for a in args {
        cmd.push(' ');
        cmd.push_str(a);
    }
    let _ = std::process::Command::new("/usr/bin/sh")
        .arg("-c")
        .arg(cmd)
        .spawn();
}

/// Jellyfin côté client seulement : sans le flatpak, l'entrée n'a pas de sens.
fn jellyfin_installe() -> bool {
    std::process::Command::new("flatpak")
        .args(["list", "--app", "--columns=application"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("org.jellyfin.JellyfinDesktop"))
        .unwrap_or(false)
}

/// Un processus de ce nom tourne-t-il ? (`/proc/<pid>/comm`, pas de fork)
fn processus_actif(nom: &str) -> bool {
    let Ok(dir) = std::fs::read_dir("/proc") else { return false };
    for e in dir.flatten() {
        let p = e.path();
        let est_pid = p
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or(false);
        if !est_pid {
            continue;
        }
        if let Ok(comm) = std::fs::read_to_string(p.join("comm")) {
            // `comm` est tronqué à 15 octets par le noyau : comparer le nom
            // entier ne matche JAMAIS un binaire au nom plus long
            // (« gpu-screen-recorder » -> « gpu-screen-reco », constaté)
            let court = &nom[..nom.len().min(15)];
            if comm.trim() == court {
                return true;
            }
        }
    }
    false
}

/// Arrête tous les processus de ce nom (SIGTERM).
fn arreter_processus(nom: &str) -> usize {
    let Ok(dir) = std::fs::read_dir("/proc") else { return 0 };
    let mut n = 0;
    for e in dir.flatten() {
        let p = e.path();
        let Some(pid) = p
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse::<i32>().ok())
        else {
            continue;
        };
        if let Ok(comm) = std::fs::read_to_string(p.join("comm")) {
            if comm.trim() == nom {
                unsafe { libc::kill(pid, libc::SIGTERM) };
                n += 1;
            }
        }
    }
    n
}

/// Nom de processus d'un binaire configuré par variable (MOUSE, RUMBLE…).
fn nom_binaire(var: &str, defaut: &str) -> String {
    std::env::var(var)
        .ok()
        .and_then(|p| {
            std::path::Path::new(&p)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| defaut.to_string())
}

/// Lance (ou ferme) une application/media du dossier `scripts/`. Détaché :
/// `flatpak ps` met quelques centaines de ms, le panneau ne doit pas attendre.
fn lancer_appli(script: &str) -> String {
    let Ok(dir) = std::env::var("SCRIPTS") else {
        return "SCRIPTS NON CONFIGURE".to_string();
    };
    let p = format!("{dir}/{script}");
    if !std::path::Path::new(&p).exists() {
        return format!("{script} ABSENT");
    }
    println!("APPLI {p}");
    match std::process::Command::new("/usr/bin/sh")
        .arg("-c")
        .arg(format!("'{p}'"))
        .spawn()
    {
        Ok(_) => format!("{}: LANCEMENT", script.trim_start_matches("toggle-").to_uppercase()),
        Err(e) => format!("KO: {e}"),
    }
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Option dont la valeur est facultative (`--clavier` seul = manette
/// détectée). `Some(None)` = option présente sans valeur, `None` = absente.
/// Sans ça, `--clavier` suivi d'une autre option prenait `--gate` pour un node.
fn arg_optionnel(args: &[String], flag: &str) -> Option<Option<String>> {
    let i = args.iter().position(|a| a == flag)?;
    match args.get(i + 1) {
        Some(v) if !v.starts_with("--") => Some(Some(v.clone())),
        _ => Some(None),
    }
}

/// toutes les occurrences d'une option répétable (ex. --gate-target)
fn arg_values(args: &[String], flag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < args.len() {
        if args[i] == flag {
            out.push(args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

/* ================= fenêtre active (script KWin -> D-Bus) ================= */

/// Jeu en cours, publié par un lanceur tant que la partie dure.
///
/// Deux fichiers, même format :
/// - `<cache de glauncher>/running.txt` : écrit par glauncher, avec `slug=`,
///   `nom=`, `pids=` et les chemins `logo=` / `icone=` **déjà résolus** ;
/// - `<dossier d'exécution>/gablue/running.txt` : écrit par gwine/lgplaunch
///   quand le paquet est lancé **sans** le launcher, avec `nom=`, `paquet=`
///   (chemin du `.wgp`/`.lgp`) et `pids=`.
///
/// C'est le **lien** entre la fenêtre active et le jeu : l'overlay ne devine
/// rien (ni classe de fenêtre, ni nom d'exécutable). Le nom et l'icône viennent
/// du **paquet** : la fenêtre d'un jeu `gwine`/`lgplaunch` porte le titre du
/// binaire et l'icône de l'exécutable, pas celles du `.wgp`/`.lgp`.
#[derive(Default, Clone, PartialEq)]
struct JeuActif {
    slug: String,
    /// nom affiché du paquet (nom du fichier sans extension)
    nom: String,
    /// chemin du `.wgp`/`.lgp` (vide quand seul glauncher publie : le lien par
    /// environnement s'appuie alors sur la cmdline du PID publié)
    paquet: String,
    pids: Vec<i32>,
    /// chemin absolu du logo (vide = visuel absent du cache : pas de bandeau)
    logo: String,
    /// chemin absolu de l'icône du paquet (vide = rien à substituer)
    icone: String,
}

/// Cache de glauncher (`GLAUNCHER_CACHE` au banc).
///
/// Le launcher lit le sien dans `config.toml` : l'overlay suit la même clé
/// (`cache_dir`, top-level) au lieu de supposer `~/.local/share`, sinon un
/// cache déplacé rendrait le logo invisible sans rien dire. Le défaut de
/// l'image reste `~/.local/share/glauncher`.
fn cache_glauncher() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("GLAUNCHER_CACHE") {
        return std::path::PathBuf::from(dir);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let xdg = std::env::var("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from(&home).join(".config"));
    if let Ok(txt) = std::fs::read_to_string(xdg.join("glauncher").join("config.toml")) {
        for ligne in txt.lines() {
            let Some(reste) = ligne.trim().strip_prefix("cache_dir") else {
                continue;
            };
            let Some(valeur) = reste.trim().strip_prefix('=') else {
                continue;
            };
            let valeur = valeur.trim().trim_matches('"').trim();
            if !valeur.is_empty() {
                return match valeur.strip_prefix("~/") {
                    Some(reste) => std::path::PathBuf::from(&home).join(reste),
                    None => std::path::PathBuf::from(valeur),
                };
            }
        }
    }
    std::path::PathBuf::from(home).join(".local/share/glauncher")
}

/// Dossier où `gwine` et `lgplaunch` publient leur partie : celui de
/// l'exécution de session, exactement comme les deux scripts le calculent
/// (`$XDG_RUNTIME_DIR/gablue`, repli `/tmp/gablue-<uid>`).
fn dossier_lanceurs() -> std::path::PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => std::path::PathBuf::from(dir).join("gablue"),
        // SAFETY : geteuid ne peut pas échouer
        None => std::path::PathBuf::from(format!("/tmp/gablue-{}", unsafe {
            libc::geteuid()
        })),
    }
}

/// Les deux publications possibles, la plus riche d'abord (glauncher résout
/// lui-même logo et icône ; gwine/lgplaunch ne publient que le paquet).
fn fichiers_jeu() -> [std::path::PathBuf; 2] {
    [
        cache_glauncher().join("running.txt"),
        dossier_lanceurs().join("running.txt"),
    ]
}

/// Jeux publiés en ce moment (ceux dont au moins un PID vit encore).
fn lire_jeux_actifs() -> Vec<JeuActif> {
    let cache = cache_glauncher();
    fichiers_jeu()
        .iter()
        .filter_map(|chemin| lire_jeu(chemin, &cache))
        .collect()
}

/// Lit un `running.txt` ; `None` si absent, vide, ou si aucun PID publié
/// n'existe encore (fichier laissé par un lanceur tué en pleine partie).
fn lire_jeu(chemin: &std::path::Path, cache: &std::path::Path) -> Option<JeuActif> {
    let texte = std::fs::read_to_string(chemin).ok()?;
    let mut jeu = JeuActif::default();
    let mut paquet = String::new();
    for ligne in texte.lines() {
        let Some((cle, valeur)) = ligne.split_once('=') else {
            continue;
        };
        match cle.trim() {
            "slug" => jeu.slug = valeur.trim().to_string(),
            "nom" => jeu.nom = valeur.trim().to_string(),
            "logo" => jeu.logo = valeur.trim().to_string(),
            "icone" => jeu.icone = valeur.trim().to_string(),
            "paquet" => paquet = valeur.trim().to_string(),
            "pids" => {
                jeu.pids = valeur
                    .split(',')
                    .filter_map(|p| p.trim().parse::<i32>().ok())
                    .collect()
            }
            _ => {}
        }
    }
    // un PID mort ne désigne plus un jeu : le fichier d'une session tuée
    // (SIGKILL du launcher) ne doit pas faire apparaître un logo au hasard
    jeu.pids
        .retain(|pid| *pid > 1 && std::path::Path::new(&format!("/proc/{pid}")).exists());
    if jeu.pids.is_empty() {
        return None;
    }
    // gwine/lgplaunch publient le PAQUET : il donne le slug, donc les visuels
    // du cache. Relus à chaque passe (une fois par seconde) : un logo
    // téléchargé après le lancement par `glauncher --art` apparaît de
    // lui-même, sans que le lanceur ait à republier quoi que ce soit.
    // Sans paquet (gwine lancé sur un `.exe` seul), le nom publié sert de
    // base : l'en-tête montre au moins le nom du programme, sans visuel.
    let origine = if paquet.is_empty() {
        jeu.nom.clone()
    } else {
        nom_paquet(&paquet)
    };
    jeu.paquet = paquet;
    if jeu.slug.is_empty() {
        jeu.slug = slugify(&origine);
    }
    if jeu.nom.is_empty() {
        jeu.nom = origine;
    }
    // Les visuels sont nommés d'après le JEU SteamGridDB (`assets/identities.txt`
    // partagé par Syncthing), pas d'après le paquet : deux `.wgp`/`.lgp` du
    // même jeu dont les noms diffèrent tombent sur les mêmes images.
    let cle = cle_visuels(cache, &jeu.slug);
    if jeu.logo.is_empty() {
        jeu.logo = visuel_png(cache, "logos", &cle);
    }
    if jeu.icone.is_empty() {
        jeu.icone = icone_png(cache, &cle, &jeu.slug);
    }
    if jeu.nom.is_empty() {
        return None;
    }
    Some(jeu)
}

/// Nom d'un paquet : nom de fichier sans l'extension (`.wgp`, `.lgp`).
fn nom_paquet(chemin: &str) -> String {
    std::path::Path::new(chemin)
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Même règle que `library::slugify` du launcher (c'est le nom de fichier des
/// visuels dans le cache : les deux doivent tomber d'accord).
fn slugify(nom: &str) -> String {
    let mut slug = String::with_capacity(nom.len());
    for ch in nom.chars() {
        if ch.is_alphanumeric() {
            slug.extend(ch.to_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_string()
}

/// `<cache>/assets/<type>/<clé>.png` s'il existe. **PNG seulement** :
/// l'overlay ne décode que ça, les autres formats du cache sont convertis par
/// `glauncher --art`.
fn visuel_png(cache: &std::path::Path, genre: &str, cle: &str) -> String {
    if cle.is_empty() {
        return String::new();
    }
    let chemin = cache
        .join("assets")
        .join(genre)
        .join(format!("{cle}.png"));
    if chemin.is_file() {
        chemin.display().to_string()
    } else {
        String::new()
    }
}

/// Clé des visuels d'un paquet : celle de **son jeu SteamGridDB** quand il est
/// identifié, sinon son slug. Même règle que `covers::key` du launcher :
/// `<id>-<nom slugifié>` (`8103-doom`), ou `<id>` seul si le nom manque.
///
/// L'identification vit dans `assets/identities.txt` (dossier partagé par
/// Syncthing), format `slug=<id>` puis, après une tabulation, le nom SGDB. Un
/// paquet absent du fichier (jamais identifié) garde son slug : ses visuels
/// restent alors propres à la machine.
fn cle_visuels(cache: &std::path::Path, slug: &str) -> String {
    if slug.is_empty() {
        return String::new();
    }
    let Ok(texte) = std::fs::read_to_string(cache.join("assets/identities.txt")) else {
        return slug.to_string();
    };
    for ligne in texte.lines() {
        let ligne = ligne.trim();
        if ligne.is_empty() || ligne.starts_with('#') {
            continue;
        }
        let Some((paquet, valeur)) = ligne.split_once('=') else {
            continue;
        };
        if paquet.trim() != slug {
            continue;
        }
        let valeur = valeur.trim();
        let (id, nom) = match valeur.split_once('\t') {
            Some((id, nom)) => (id.trim(), nom.trim()),
            None => match valeur.split_once(' ') {
                Some((id, nom)) => (id.trim(), nom.trim()),
                None => (valeur, ""),
            },
        };
        let Ok(id) = id.parse::<u64>() else {
            continue;
        };
        return if nom.is_empty() {
            id.to_string()
        } else {
            format!("{id}-{}", slugify(nom))
        };
    }
    slug.to_string()
}

/// Icône du jeu, même ordre que le launcher : **`assets/icons/<clé>.png`
/// d'abord** (icône SteamGridDB, y compris celle choisie à la main — le dossier
/// `assets/` est partagé entre postes, un choix fait ailleurs doit gagner),
/// puis `<id>.png` (visuel écrit avant de connaître le nom du jeu), puis
/// l'icône extraite du paquet (`pack-icons/<slug>.png`, propre à la machine).
fn icone_png(cache: &std::path::Path, cle: &str, slug: &str) -> String {
    let icons = cache.join("assets/icons");
    let mut essais = vec![icons.join(format!("{cle}.png"))];
    if let Some((id, _)) = cle.split_once('-') {
        essais.push(icons.join(format!("{id}.png")));
    }
    essais.push(cache.join("pack-icons").join(format!("{slug}.png")));
    essais
        .into_iter()
        .find(|chemin| chemin.is_file())
        .map(|chemin| chemin.display().to_string())
        .unwrap_or_default()
}

/// Session POSIX d'un processus (champ `session` de `/proc/<pid>/stat`).
fn session_of(pid: i32) -> Option<i32> {
    if pid < 1 {
        return None;
    }
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // `pid (comm) état ppid pgrp session …` : `comm` peut contenir des espaces
    // et des parenthèses, d'où la découpe après la dernière
    let reste = stat.rsplit_once(')').map(|(_, reste)| reste)?;
    let mut champs = reste.split_whitespace();
    champs.next()?; // état
    champs.next()?; // ppid
    champs.next()?; // pgrp
    champs.next()?.parse().ok()
}

/// Variables que gwine et lgplaunch laissent dans l'environnement du jeu, avec
/// le chemin du paquet lancé. C'est la seule trace qui survit à tous les
/// `fork`/`exec` d'un jeu.
const ENV_PAQUET: [&str; 2] = ["GWINE_WGP_FILE", "LGPACK_FILE"];

/// Chemin de paquet lu dans un environnement `KEY=valeur\0…` (vide = aucune
/// des deux variables, ou valeur vide).
fn paquet_dans_environ(brut: &[u8]) -> Option<String> {
    for entree in brut.split(|octet| *octet == 0) {
        let Ok(texte) = std::str::from_utf8(entree) else {
            continue;
        };
        for cle in ENV_PAQUET {
            if let Some(valeur) = texte
                .strip_prefix(cle)
                .and_then(|reste| reste.strip_prefix('='))
            {
                let valeur = valeur.trim();
                if !valeur.is_empty() {
                    return Some(valeur.to_string());
                }
            }
        }
    }
    None
}

/// Paquet annoncé par l'environnement d'un processus (`None` si illisible ou
/// sans marqueur).
fn paquet_du_processus(pid: i32) -> Option<String> {
    if pid < 1 {
        return None;
    }
    let brut = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    paquet_dans_environ(&brut)
}

/// Vrai si le chemin est un **argument entier** de la cmdline du processus.
/// Comparaison d'arguments, jamais de sous-chaîne : deux jeux peuvent partager
/// un préfixe de chemin.
fn cmdline_contient(pid: i32, chemin: &str) -> bool {
    if pid < 1 {
        return false;
    }
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|brut| {
            brut.split(|octet| *octet == 0)
                .any(|arg| arg == chemin.as_bytes())
        })
        .unwrap_or(false)
}

/// Le jeu auquel appartient cette fenêtre, s'il y en a un.
///
/// Quatre liens, du plus sûr au plus large :
/// 1. le PID de la fenêtre est publié tel quel ;
/// 2. il descend d'un PID publié (jeu natif, jeu dans son sandbox) ;
/// 3. l'**environnement** du processus nomme le paquet (`GWINE_WGP_FILE`,
///    `LGPACK_FILE`) et ce chemin est celui publié — ou un argument de la
///    cmdline d'un PID publié (cas où seul glauncher publie) ;
/// 4. il est dans la **même session** qu'un descendant publié : Wine reparente
///    ses processus à systemd, la fenêtre n'est donc plus dans l'arbre, mais
///    elle garde la session créée par `bwrap --new-session`.
///
/// Le lien 3 est celui qui sauve les jeux à launcher interne (Steam, Unity) :
/// leurs processus sont reparentés à systemd **et** prennent chacun leur propre
/// session (setsid du wineserver), donc ni l'arbre ni la session ne les
/// rattachent (vécu Sonic Superstars 19/11/2026). La session de gpad est
/// exclue du lien 4 : un paquet lancé depuis un terminal est dans la session
/// du bureau, et toutes les fenêtres matcheraient.
fn jeu_de(jeux: &[JeuActif], pid: i32) -> Option<JeuActif> {
    jeu_de_liens(jeux, pid, true)
}

/// Cœur de `jeu_de` ; `par_session` coupe le quatrième lien.
///
/// Ce lien est un raccourci sûr pour la **fenêtre active** — une seule
/// candidate, et un jeu Wine y gagne son rattachement. Il ne vaut **jamais**
/// pour une liste : en session console tout (KWin, glauncher, outils, jeu)
/// vit dans la même session, et toute fenêtre comme tout flux du poste serait
/// attribué au jeu (mesuré le 29/11/2026 au banc : `BASCULE
/// jeu=Some("glauncher")`, et la musique du menu aurait été prise pour le son
/// du jeu).
fn jeu_de_liens(jeux: &[JeuActif], pid: i32, par_session: bool) -> Option<JeuActif> {
    if pid < 1 {
        return None;
    }
    for jeu in jeux {
        if jeu.pids.contains(&pid) {
            return Some(jeu.clone());
        }
    }
    let ma_session = session_of(std::process::id() as i32);
    let paquet_fenetre = paquet_du_processus(pid);
    for jeu in jeux {
        let mut arbre: Vec<i32> = Vec::new();
        for racine in &jeu.pids {
            arbre.extend(descendants(*racine));
        }
        if arbre.contains(&pid) {
            return Some(jeu.clone());
        }
        if let Some(paquet) = &paquet_fenetre {
            let meme_paquet = if jeu.paquet.is_empty() {
                jeu.pids.iter().any(|p| cmdline_contient(*p, paquet))
            } else {
                jeu.paquet == *paquet
            };
            if meme_paquet {
                return Some(jeu.clone());
            }
        }
        if !par_session {
            continue;
        }
        let Some(session) = session_of(pid) else {
            continue;
        };
        if Some(session) == ma_session {
            continue;
        }
        let mut sessions: Vec<Option<i32>> = jeu.pids.iter().map(|p| session_of(*p)).collect();
        sessions.extend(arbre.iter().map(|p| session_of(*p)));
        if sessions.contains(&Some(session)) {
            return Some(jeu.clone());
        }
    }
    None
}

/// Deux publications désignent-elles le **même** jeu ? Le même jeu peut être
/// publié deux fois (glauncher écrit `slug=`, gwine/lgplaunch écrivent
/// `paquet=`) : le paquet est la clé la plus sûre quand les deux le portent,
/// le slug sert de repli (il est calculé de la même façon des deux côtés), et
/// les PID restent le dernier recours.
fn meme_jeu(a: &JeuActif, b: &JeuActif) -> bool {
    if !a.paquet.is_empty() && !b.paquet.is_empty() {
        return a.paquet == b.paquet;
    }
    if !a.slug.is_empty() && !b.slug.is_empty() {
        return a.slug == b.slug;
    }
    a.pids.iter().any(|p| b.pids.contains(p))
}

/// Flux audio du jeu actif.
///
/// **Les quatre liens de `jeu_de`**, pas le seul arbre des PID du lanceur : un
/// jeu Wine reparente à systemd le processus qui émet le son (il prend sa
/// propre session), qui n'est donc ni publié ni descendant. C'est le lien par
/// environnement (`GWINE_WGP_FILE`/`LGPACK_FILE`) qui le rattache — le même
/// que celui du logo. Sans ça la ligne `VOLUME JEU` restait absente alors que
/// le flux existait (vécu gen1 29/11/2026 : DQ7 via gwine, `WIN pid=6576`,
/// flux `#224` à 100 %, `SON jeu=None`).
///
/// Les applications compagnes sont exclues : leur nom peut contenir celui du
/// jeu, et leur son ne doit jamais être pris pour le sien. Le lien par
/// session de `jeu_de` est **coupé** : en console, la musique du launcher ou
/// d'un outil vit dans la même session que le jeu et serait prise pour lui.
fn flux_jeu_actif(
    jeux: &[JeuActif],
    actif: &JeuActif,
    flux: &[audio::Flux],
) -> Option<audio::Flux> {
    flux.iter()
        .filter(|f| f.pid > 0 && !audio::est_compagne(&f.nom))
        .find(|f| jeu_de_liens(jeux, f.pid, false).is_some_and(|jeu| meme_jeu(&jeu, actif)))
        .cloned()
}

/// Une info KWin annonce-t-elle une **vraie** fenêtre ? Le script envoie une
/// info entièrement vide quand il rejette la fenêtre active (pas de
/// `normalWindow`, `skipTaskbar`…) ; une fenêtre réelle peut n'avoir **aucun
/// titre** (Project Midas : titre SDL vide) et n'est alors identifiable que par
/// sa classe. Tester le titre seul faisait passer un jeu au premier plan pour
/// « aucune fenêtre ».
fn fenetre_annoncee(caption: &str, class: &str) -> bool {
    !(caption.is_empty() && class.is_empty())
}

/// La **dernière vraie fenêtre** (jeu ou appli) appartient-elle à un jeu
/// publié ? `jeu` = oui, `autre` = non, `inconnu` = aucune info (KWin muet).
///
/// Sert à l'étiquette d'une capture : un jeu peut tourner pendant qu'on
/// regarde une appli, et la capture de l'appli ne doit pas porter le nom du
/// jeu (demandé le 29/11/2026). Le lien est celui de `jeu_de_liens` sans la
/// session, comme la bascule : en console, glauncher partage la session du jeu.
fn etiquette_de(derniere: Option<&WinInfo>, jeux: &[JeuActif]) -> &'static str {
    let Some(f) = derniere else {
        return "inconnu";
    };
    if f.pid <= 1 {
        return "inconnu";
    }
    if jeu_de_liens(jeux, f.pid, false).is_some() {
        "jeu"
    } else {
        "autre"
    }
}

/// Fenêtre active telle que KWin la voit, poussée par `kwin/wininfo.js`.
#[derive(Default, Clone, PartialEq)]
struct WinInfo {
    caption: String,
    class: String,
    pid: i32,
    /// nom du .desktop (sert à retrouver l'icône)
    desktop: String,
    fullscreen: bool,
    /// UUID KWin (`internalId`) de la fenêtre active : **ancre** du cyclage
    /// L2/R2 (le script la cherche dans la liste, il ne devine pas)
    uuid: String,
}

/// Une fenêtre de la liste (pour la page « fenêtres »).
#[derive(Default, Clone, PartialEq)]
struct Fenetre {
    caption: String,
    class: String,
    pid: i32,
    /// desktopFileName : sert à retrouver l'icône de la ligne
    desktop: String,
    /// UUID KWin (`internalId`) : sert à réactiver la bonne fenêtre
    uuid: String,
    active: bool,
}

/// Script KWin de la bascule jeu ⇄ application compagne.
///
/// L'activation seule ne suffit pas : la fenêtre du jeu est plein écran, donc
/// dans la couche au-dessus des fenêtres normales — l'app restait derrière
/// (constaté le 23/11/2026). Le plein écran du jeu est donc piloté en même
/// temps que l'activation, dans un seul script (deux chargements KWin se
/// marcheraient dessus).
/// Flux audio du jeu dont la fenêtre a ce PID.
///
/// Deux sources : l'arbre du PID de la fenêtre, puis les liens
/// PID / descendance / **environnement** de `jeu_de` (sans la session : en
/// console tout le poste la partage, une musique du lanceur serait prise pour
/// le jeu). C'est ce qui couvre un jeu Wine dont le processus audio est
/// reparenté à systemd, et une musique lancée par le lanceur n'est jamais
/// coupée avec le jeu.
fn fluxs_du_jeu(jeux: &[JeuActif], fenetre: i32, flux: &[audio::Flux]) -> Vec<audio::Flux> {
    if fenetre <= 1 {
        return Vec::new();
    }
    let mut pids = vec![fenetre];
    pids.extend(descendants(fenetre));
    let actif = jeu_de_liens(jeux, fenetre, false);
    flux.iter()
        .filter(|f| f.pid > 0 && !audio::est_compagne(&f.nom))
        .filter(|f| {
            pids.contains(&f.pid)
                || actif.as_ref().is_some_and(|a| {
                    jeu_de_liens(jeux, f.pid, false).is_some_and(|j| meme_jeu(&j, a))
                })
        })
        .cloned()
        .collect()
}

/// Flux audio de l'application compagne.
///
/// Le **nom** du flux ne suffit pas : `tvqt` (Gablue TV) joue par un `mpv`
/// enfant, et PipeWire publie `application.name = "mpv"` — aucune chaîne de
/// `est_compagne` n'y apparaît, donc `VOLUME APP` manquait alors que la vidéo
/// sonnait (signalé le 29/11/2026). Le **PID** règle ça : le flux d'un enfant
/// de la fenêtre de l'app (ou de l'app elle-même, le client PipeWire publie
/// souvent le PID du parent) lui appartient. Le nom reste le repli quand la
/// fenêtre de l'app n'est pas connue.
fn flux_app(flux: &[audio::Flux], app: &Fenetre) -> Option<audio::Flux> {
    let mut pids = vec![app.pid];
    pids.extend(descendants(app.pid));
    flux.iter()
        .find(|f| f.pid > 0 && pids.contains(&f.pid) && !f.nom.is_empty())
        .or_else(|| {
            flux.iter()
                .find(|f| !f.nom.is_empty() && audio::est_compagne(&f.nom))
        })
        .cloned()
}

fn script_bascule(jeu: &str, cible: &str, jeu_plein_ecran: bool) -> String {
    // Le jeu passe **en icône** quand on va vers l'app : retirer `fullScreen`
    // ne suffit pas pour un jeu XWayland/Proton, qui garde la taille de
    // l'écran (windowed plein écran) et couvre alors l'app — ou la reprend
    // aussitôt le focus (SetForegroundWindow de Wine) : l'app apparaissait
    // une fraction de seconde puis le jeu revenait (signalé le 25/11/2026).
    // Minimisé, il ne peut plus reprendre la main ; on le restaure en revenant.
    format!(
        "var ws = workspace.stackingOrder;\n\
         for (var i = 0; i < ws.length; i++) {{\n\
         \x20   var w = ws[i];\n\
         \x20   if (String(w.internalId) === \"{jeu}\") {{\n\
         \x20       w.fullScreen = {plein};\n\
         \x20       w.keepAbove = false;\n\
         \x20       w.minimized = {cache};\n\
         \x20   }}\n\
         \x20   if (String(w.internalId) === \"{cible}\") {{\n\
         \x20       w.minimized = false;\n\
         \x20       w.keepAbove = false;\n\
         \x20       workspace.activeWindow = w;\n\
         \x20   }}\n\
         }}\n",
        plein = if jeu_plein_ecran { "true" } else { "false" },
        cache = if jeu_plein_ecran { "false" } else { "true" },
    )
}

impl Fenetre {
    /// Nom affichable : le titre, ou la classe quand la fenêtre n'en a pas
    /// (Project Midas envoie un titre vide) — une ligne sans texte serait
    /// inutilisable dans la page FENETRES et dans le statut d'activation.
    fn titre(&self) -> &str {
        if self.caption.is_empty() {
            &self.class
        } else {
            &self.caption
        }
    }
}

/// Ce que le script KWin pousse : la fenêtre active et, sur demande, la liste.
#[derive(Default)]
struct Partage {
    info: WinInfo,
    /// Dernière fenêtre **réelle** poussée par KWin, jamais effacée quand le
    /// panneau lui-même devient la fenêtre active (`Info` vide, filtré par
    /// `wininfo.js`). C'est elle que `etiquette` renvoie : la capture doit
    /// porter le nom du jeu seulement si c'était lui qui était devant
    /// (demandé le 29/11/2026).
    derniere: WinInfo,
    liste: Vec<Fenetre>,
    /// nombre d'entrées annoncé par `Fin(n)` : 0 = liste pas (encore) arrivée
    fin: usize,
    /// au moins un `Info` reçu (preuve que le script KWin tourne vraiment)
    recu: bool,
    /// instant du dernier `Info` : le script pousse toutes les 300 ms, donc
    /// plusieurs secondes de silence = script déchargé (KWin redémarré)
    dernier: Option<Instant>,
}

struct WinPartage(Arc<Mutex<Partage>>);

#[zbus::interface(name = "org.gablue.Win")]
impl WinPartage {
    fn info(
        &self,
        caption: &str,
        class: &str,
        pid: i32,
        desktop: &str,
        fullscreen: bool,
        uuid: &str,
    ) {
        if let Ok(mut p) = self.0.lock() {
            p.info.caption = caption.to_string();
            p.info.class = class.to_string();
            p.info.pid = pid;
            p.info.desktop = desktop.to_string();
            p.info.fullscreen = fullscreen;
            p.info.uuid = uuid.to_string();
            // `Info` vide = fenêtre filtrée (le panneau, le bureau…) : la
            // dernière vraie fenêtre reste celle d'avant, pour l'étiquette.
            if fenetre_annoncee(caption, class) {
                p.derniere = p.info.clone();
            }
            p.recu = true;
            p.dernier = Some(Instant::now());
        }
    }

    /// Une fenêtre de la liste (`lister.js` en pousse une par appel).
    fn entree(
        &self,
        index: i32,
        caption: &str,
        class: &str,
        pid: i32,
        uuid: &str,
        desktop: &str,
        active: bool,
    ) {
        if let Ok(mut p) = self.0.lock() {
            let i = index.max(0) as usize;
            while p.liste.len() <= i {
                p.liste.push(Fenetre::default());
            }
            eprintln!("DBG entree[{i}] class={class}");
            p.liste[i] = Fenetre {
                caption: caption.to_string(),
                class: class.to_string(),
                pid,
                desktop: desktop.to_string(),
                uuid: uuid.to_string(),
                active,
            };
        }
    }

    /// Fin de liste : `total` = nombre de fenêtres poussées.
    fn fin(&self, total: i32) {
        if let Ok(mut p) = self.0.lock() {
            let total = total.max(0) as usize;
            p.liste.truncate(total);
            p.fin = total;
            eprintln!("DBG fin total={total} liste={}", p.liste.len());
        }
    }
}

/// Service D-Bus du panneau : KWin n'a pas de méthode « fenêtre active », un
/// script pousse donc l'info ici. Le thread de service vit tant que l'overlay
/// vit ; le script est déchargé à la fermeture (son QTimer part avec lui).
fn demarrer_wininfo(bus: &str) -> Option<Arc<Mutex<Partage>>> {
    let etat = Arc::new(Mutex::new(Partage::default()));
    // La connexion et le NOM sont pris ICI, avant tout script KWin : sinon le
    // premier `callDBus` du script (exécuté au chargement) part vers un nom
    // que personne ne possède encore — il échoue et le script s'arrête avant
    // d'avoir créé son QTimer (constaté : aucun « WIN », aucune erreur).
    let conn = zbus::blocking::Connection::session().ok()?;
    conn.object_server().at("/win", WinPartage(etat.clone())).ok()?;
    if conn.request_name(bus).is_err() {
        eprintln!("wininfo: nom {bus} déjà pris");
        return None;
    }
    // l'executor de zbus tourne dans son propre thread : il suffit de garder
    // la connexion vivante
    std::thread::spawn(move || {
        let _conn = conn;
        loop {
            std::thread::park();
        }
    });
    Some(etat)
}

/// Pilotage de KWin par D-Bus (`/Scripting`) : charger/exécuter/décharger.
struct KBus {
    conn: zbus::blocking::Connection,
}

/// Nom de l'écran qui a le focus, vu par KWin : sortie de la fenêtre active,
/// ou celle sous le pointeur quand aucune fenêtre n'est active. None = KWin
/// injoignable ou méthode absente (aucun déplacement, comportement d'avant).
fn nom_ecran_focus(conn: &zbus::blocking::Connection) -> Option<String> {
    let r = conn
        .call_method(
            Some("org.kde.KWin"),
            "/KWin",
            Some("org.kde.KWin"),
            "activeOutputName",
            &(),
        )
        .ok()?;
    r.body()
        .deserialize::<String>()
        .ok()
        .filter(|n| !n.is_empty())
}

impl KBus {
    fn nouveau() -> Option<Self> {
        zbus::blocking::Connection::session()
            .ok()
            .map(|conn| Self { conn })
    }

    fn ecran_focus(&self) -> Option<String> {
        nom_ecran_focus(&self.conn)
    }

    fn charger(&self, chemin: &str, nom: &str) -> Option<i32> {
        let r = match self.conn.call_method(
            Some("org.kde.KWin"),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "loadScript",
            &(chemin, nom),
        ) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("kwin loadScript: {e}");
                return None;
            }
        };
        match r.body().deserialize::<i32>() {
            Ok(id) => {
                eprintln!("kwin: loadScript({chemin}, {nom}) -> id={id}");
                Some(id)
            }
            Err(e) => {
                eprintln!("kwin loadScript corps: {e}");
                None
            }
        }
    }

    /// Démarre les scripts chargés via `Scripting.start()`.
    ///
    /// On n'appelle PAS `Script{id}.run()` : côté KWin, `Script::run()` sort
    /// sans rien faire si `running()` ou `m_starting` est vrai, et le chemin
    /// `/Scripting/Script{id}` peut encore désigner le script PRÉCÉDENT (les
    /// ids sont réutilisés, `unloadScript` détruit en différé). Résultat
    /// observé : `loadScript` rend un id, `run` répond sans erreur, et le
    /// script ne s'exécute jamais. `start()` parcourt la vraie liste de
    /// scripts et ignore ceux qui tournent déjà.
    fn demarrer_scripts(&self) -> bool {
        match self.conn.call_method(
            Some("org.kde.KWin"),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "start",
            &(),
        ) {
            Ok(_) => true,
            Err(e) => {
                eprintln!("kwin start: {e}");
                false
            }
        }
    }

    fn decharger(&self, nom: &str) -> bool {
        self.conn
            .call_method(
                Some("org.kde.KWin"),
                "/Scripting",
                Some("org.kde.kwin.Scripting"),
                "unloadScript",
                &(nom,),
            )
            .is_ok()
    }

    /// Script jetable : chargé, exécuté, déchargé.
    fn un_shot(&self, chemin: &str, nom: &str) -> bool {
        let Some(_id) = self.charger(chemin, nom) else {
            return false;
        };
        let ok = self.demarrer_scripts();
        let _ = self.decharger(nom);
        ok
    }

    /// Charge et exécute sans décharger : pour un script qui émet des
    /// `callDBus` différés (la liste des fenêtres), le déchargement immédiat
    /// peut perdre les appels encore en file. L'appelant décharge après
    /// réception.
    fn lancer_nomme(&self, chemin: &str, nom: &str) -> bool {
        let Some(_id) = self.charger(chemin, nom) else {
            return false;
        };
        self.demarrer_scripts()
    }

    /// Charge le script qui pousse la fenêtre active (nom fixe -> on peut le
    /// décharger proprement à la fermeture).
    fn demarrer_wininfo(&self, chemin: &str, nom: &str) -> bool {
        let Some(_id) = self.charger(chemin, nom) else {
            return false;
        };
        self.demarrer_scripts()
    }
}

/* ====================== icône de la fenêtre active ====================== */

/// Image RGBA prête à blitter.
struct Icone {
    w: i32,
    h: i32,
    px: Vec<u8>,
}

/// Hauteur maximale du logo d'un jeu au-dessus de l'en-tête (px). Au-delà, le
/// bandeau mangerait la liste : un logo SteamGridDB est une image large, sa
/// hauteur utile tient largement dans 96 px sur un panneau de 480.
const LOGO_MAX_H: i32 = 96;

/// Espace **identique** au-dessus et au-dessous du logo (demandé le 19/11 :
/// le premier jet laissait 10 px en haut et 60 en bas, l'écart venant des 50 px
/// de marge fixe de l'en-tête, d'où le calcul de `decalage_logo`).
const LOGO_MARGE: i32 = 16;

/// Cherche `<name>.{png,svg}` dans les thèmes/tailles usuels. Deux dispositions
/// coexistent : `hicolor/48x48/apps/x` et `breeze/apps/48/x`.
fn chercher_icone(nom: &str) -> Option<std::path::PathBuf> {
    if nom.is_empty() {
        return None;
    }
    // `Icon=` peut être un CHEMIN ABSOLU (ES-DE : ~/AppImages/.icons/esde, un SVG
    // sans extension) : on le prend tel quel avant de chercher dans les thèmes.
    if nom.starts_with('/') {
        for cand in [nom.to_string(), format!("{nom}.png"), format!("{nom}.svg")] {
            let p = std::path::PathBuf::from(cand);
            if p.is_file() {
                return Some(p);
            }
        }
        return None;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let racines = [
        format!("{home}/.local/share/icons"),
        "/var/lib/flatpak/exports/share/icons".to_string(),
        format!("{home}/.local/share/flatpak/exports/share/icons"),
        "/usr/share/icons".to_string(),
        "/usr/local/share/icons".to_string(),
    ];
    let themes = ["hicolor", "breeze", "breeze-dark", "Adwaita", "AdwaitaLegacy"];
    // « apps » ne suffit pas : video-display (Gablue TV) vit dans devices chez
    // Adwaita (scalable) et dans legacy chez AdwaitaLegacy.
    let categories = ["apps", "devices", "legacy"];
    // deux conventions : « 48x48 » (hicolor) et « 48 » (breeze/apps/48)
    let tailles = [
        "128x128", "128", "96x96", "96", "64x64", "64", "48x48", "48", "32x32", "32", "256x256",
        "256", "scalable",
    ];
    for r in &racines {
        for t in themes {
            for taille in tailles {
                for ext in ["png", "svg"] {
                    for cat in categories {
                        for cand in [
                            format!("{r}/{t}/{taille}/{cat}/{nom}.{ext}"),
                            format!("{r}/{t}/{cat}/{taille}/{nom}.{ext}"),
                        ] {
                            let p = std::path::PathBuf::from(cand);
                            if p.is_file() {
                                return Some(p);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Décode un PNG en RGBA (les SVG ont été rastérisés avant).
fn lire_png(chemin: &std::path::Path) -> Option<Icone> {
    let donnees = std::fs::read(chemin).ok()?;
    lire_png_depuis(&donnees)
}

/// Idem depuis la mémoire : les glyphes de manette sont **embarqués** dans le
/// binaire (`include_bytes!`), pas lus sur le disque au démarrage.
fn lire_png_depuis(donnees: &[u8]) -> Option<Icone> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(donnees));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as i32, info.height as i32);
    let px = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()]
            .chunks(3)
            .flat_map(|c| [c[0], c[1], c[2], 0xff])
            .collect(),
        png::ColorType::Grayscale => buf[..info.buffer_size()]
            .iter()
            .flat_map(|g| [*g, *g, *g, 0xff])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf[..info.buffer_size()]
            .chunks(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        _ => return None,
    };
    Some(Icone { w, h, px })
}

/// Délai minimal entre deux pas au **stick** (le D-pad n'est pas concerné) :
/// en dessous, un stick qui traverse le seuil d'un coup ou rebondit ferait
/// sauter deux ou trois lignes d'un même geste.
const PAS_MIN: Duration = Duration::from_millis(140);

/// Taille des glyphes de manette dans l'aide du bas (un peu plus grands
/// qu'avant : à 21 px les lettres des boutons restaient illisibles).
const TAILLE_GLYPHE: i32 = 24;

/// Script KWin jetable du cyclage L2/R2 : `__CIBLE__` = UUID de la fenêtre
/// active, `__SENS__` = -1 (précédente) / +1 (suivante),
/// `__MASQUER_LAUNCHER__` = `true` en console pendant une partie (l'écran noir
/// de glauncher reste ouvert derrière le jeu et ne doit pas être une cible).
const CYCLE_JS: &str = r#"var cible = "__CIBLE__";
var sens = __SENS__;
var masquerLauncher = __MASQUER_LAUNCHER__;
var ws = workspace.stackingOrder;
var l = [];
for (var i = 0; i < ws.length; i++) {
    var w = ws[i];
    if (!w.normalWindow || w.skipTaskbar || !w.resourceClass) {
        continue;
    }
    if (masquerLauncher && String(w.resourceClass) === "glauncher") {
        continue;
    }
    l.push(w);
}
l.sort(function (a, b) {
    var ga = a.frameGeometry, gb = b.frameGeometry;
    if (ga.x !== gb.x) { return ga.x - gb.x; }
    if (ga.y !== gb.y) { return ga.y - gb.y; }
    var ia = String(a.internalId), ib = String(b.internalId);
    return ia < ib ? -1 : (ia > ib ? 1 : 0);
});
if (l.length) {
    var j = -1;
    for (var i = 0; i < l.length; i++) {
        if (String(l[i].internalId) === cible) { j = i; break; }
    }
    if (j < 0) { j = l.indexOf(workspace.activeWindow); }
    if (j < 0) { j = sens > 0 ? -1 : 0; }
    j = (j + sens + l.length) % l.length;
    workspace.activeWindow = l[j];
}
"#;

/// Sigles qui restent en capitales dans les libellés de MODERNE.
const SIGLES: [&str; 14] = [
    "fps", "vrr", "tv", "hud", "rec", "usb", "bt", "ok", "dpad", "l1", "r1", "l2", "r2",
    "hdmi",
];

/// Mots accentués (le source est en capitales ASCII, la TTF sait afficher les
/// accents ; sans ça « FENETRE » et « DUREE » restent fautifs en français).
const ACCENTS: [(&str, &str); 50] = [
    ("fenetre", "fenêtre"),
    ("fenetres", "Fenêtres"),
    ("duree", "durée"),
    ("ecran", "écran"),
    ("reglages", "réglages"),
    ("arret", "arrêt"),
    ("arreter", "arrêter"),
    ("eteindre", "éteindre"),
    ("deconnecter", "déconnecter"),
    ("demarrer", "démarrer"),
    ("redemarrer", "redémarrer"),
    ("precedent", "précédent"),
    ("defaut", "défaut"),
    ("pret", "prêt"),
    ("video", "vidéo"),
    ("masque", "masqué"),
    ("depart", "départ"),
    ("mangohud", "MangoHud"),
    ("emulationstation", "EmulationStation"),
    ("jellyfin", "Jellyfin"),
    ("youtube", "YouTube"),
    ("retro", "Retro"),
    ("connectee", "connectée"),
    ("connectees", "connectées"),
    ("appairee", "appairée"),
    ("appairees", "appairées"),
    ("deconnectee", "déconnectée"),
    ("trouvee", "trouvée"),
    ("arretee", "arrêtée"),
    ("deja", "déjà"),
    ("oublie", "oublié"),
    ("deconnexion", "déconnexion"),
    ("recherche", "recherche"),
    ("manettes", "manettes"),
    ("appairage", "appairage"),
    ("reseau", "réseau"),
    ("reseaux", "réseaux"),
    ("wifi", "Wi-Fi"),
    ("connecte", "connecté"),
    ("deconnecte", "déconnecté"),
    ("connecter", "connecter"),
    ("securise", "sécurisé"),
    ("securite", "sécurité"),
    ("annule", "annulé"),
    ("annulee", "annulée"),
    ("entree", "entrée"),
    ("entrees", "entrées"),
    ("audio", "audio"),
    ("terminee", "terminée"),
    ("deplace", "déplacé"),
];

/// Axe evdev → −1..1 (0 au centre), d'après la plage réelle du périphérique.
/// **Borné** : un périphérique peut annoncer une plage étroite (`0..1`) et
/// envoyer bien au-delà ; sans borne, un seul événement produisait un
/// déplacement de 2 Gpx (débordement constaté sur la manette de banc).
fn norme_axe(v: i32, plage: (i32, i32)) -> f64 {
    let (mn, mx) = plage;
    let demi = ((mx - mn) / 2).max(1) as f64;
    ((v as f64 - (mn as f64 + demi)) / demi).clamp(-1.0, 1.0)
}

/// Position mémorisée du clavier (`~/.config/gablue/gpad-clavier`), en pixels
/// écran : déplacé au stick droit, il doit revenir au même endroit.
fn pos_clavier_fichier() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .map(|h| std::path::PathBuf::from(h).join(".config/gablue/gpad-clavier"))
}

fn lire_pos_clavier() -> Option<(i32, i32)> {
    let txt = std::fs::read_to_string(pos_clavier_fichier()?).ok()?;
    let mut mots = txt.split_whitespace();
    Some((mots.next()?.parse().ok()?, mots.next()?.parse().ok()?))
}

fn ecrire_pos_clavier(x: i32, y: i32) {
    let Some(p) = pos_clavier_fichier() else { return };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, format!("{x} {y}\n"));
}

/// Libellé lisible pour le style MODERNE : « CHOISIR FENETRE » → « Choisir
/// fenêtre ». Ne touche QUE nos libellés (entièrement en capitales) : les
/// légendes de fenêtres, les noms d'applis et les valeurs gardent leur casse.
/// Le RETRO garde ses capitales (police bitmap, aucune minuscule).
fn joli(s: &str) -> String {
    // jamais de minuscule = libellé maison ; sinon (légende, nom propre) : tel quel
    if s.chars().any(|c| c.is_lowercase()) || !s.chars().any(|c| c.is_alphabetic()) {
        return s.to_string();
    }
    // quelques libellés dont la casse de phrase serait ambiguë
    match s {
        "STOP ENREGISTRER" => return "Arrêter la vidéo".to_string(),
        "SAUVER REPLAY" => return "Sauver le replay".to_string(),
        "ARRETER LE REPLAY" => return "Arrêter le replay".to_string(),
        "BLOQUE (REC)" => return "Bloqué (REC)".to_string(),
        "INACTIF" => return "Inactif".to_string(),
        _ => {}
    }
    let mut out = String::with_capacity(s.len());
    let mut premier = true;
    for (i, mot) in s.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        // ponctuation de tête et de queue : « (REC) », « A: », « ? »
        let debut = mot.len() - mot.trim_start_matches(|c: char| !c.is_alphanumeric()).len();
        let tete = &mot[..debut];
        let reste = &mot[debut..];
        // `queue` compte la ponctuation de FIN ; le cœur s'arrête avant elle
        // (`..fin` coupait à la longueur de la queue, donc cœur vide)
        let queue = reste.len() - reste.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
        let coeur = &reste[..reste.len() - queue];
        let queue = &reste[reste.len() - queue..];
        out.push_str(tete);
        if coeur.contains('\'') || coeur.contains('-') {
            // mot composé : « D'AFFICHAGE », « SOUS-TITRES ». Il n'est pas
            // « entièrement alphabétique », donc il restait en CAPITALES au
            // milieu d'un libellé en casse de phrase — « Options d'AFFICHAGE »
            // (constaté le 25/11/2026). Chaque partie passe par la règle
            // commune, l'apostrophe ou le tiret restant tels quels.
            out.push_str(&casse_mot(coeur, &mut premier));
        } else if coeur.chars().count() < 2 || !coeur.chars().all(|c| c.is_ascii_alphabetic()) {
            // « L1 », « A », « 60 », « MM:SS » : rien à casser
            out.push_str(coeur);
        } else {
            out.push_str(&casse_partie(coeur, &mut premier));
        }
        out.push_str(queue);
    }
    out
}

/// Casse d'un mot composé (`D'AFFICHAGE`, `SOUS-TITRES`) : les parties
/// alphabétiques passent par `casse_partie`, les séparateurs sont recopiés.
fn casse_mot(mot: &str, premier: &mut bool) -> String {
    let mut out = String::with_capacity(mot.len());
    let mut partie = String::new();
    for c in mot.chars() {
        if c.is_ascii_alphabetic() {
            partie.push(c);
            continue;
        }
        if !partie.is_empty() {
            out.push_str(&casse_partie(&partie, premier));
            partie.clear();
        }
        out.push(c);
    }
    if !partie.is_empty() {
        out.push_str(&casse_partie(&partie, premier));
    }
    out
}

/// Une partie alphabétique d'un libellé : sigles et noms propres intacts,
/// accents rétablis, et la **première** partie du libellé prend une majuscule.
/// Une partie d'une seule lettre est une élision française (« d'affichage »),
/// jamais un sigle.
fn casse_partie(mot: &str, premier: &mut bool) -> String {
    if mot.chars().count() < 2 {
        return mot.to_ascii_lowercase();
    }
    let bas = mot.to_ascii_lowercase();
    let mut rendu = if SIGLES.contains(&bas.as_str()) {
        mot.to_string()
    } else {
        match ACCENTS.iter().find(|(k, _)| *k == bas.as_str()) {
            Some((_, v)) => v.to_string(),
            None => bas,
        }
    };
    if *premier {
        let mut cs = rendu.chars();
        if let Some(c) = cs.next() {
            rendu = c.to_uppercase().collect::<String>() + cs.as_str();
        }
        *premier = false;
    }
    rendu
}

/// Glyphes de manette embarqués (Xelu, CC0 — `assets/glyphes/README-Xelu-CC0.txt`).
/// Deux familles : `ps` (croix/rond/carré/triangle) et `xbox` (A/B/X/Y).
macro_rules! jeu_glyphes {
    ($dossier:literal) => {
        [
            ("a", include_bytes!(concat!("../assets/glyphes/", $dossier, "/a.png"))),
            ("b", include_bytes!(concat!("../assets/glyphes/", $dossier, "/b.png"))),
            ("x", include_bytes!(concat!("../assets/glyphes/", $dossier, "/x.png"))),
            ("y", include_bytes!(concat!("../assets/glyphes/", $dossier, "/y.png"))),
            ("dpad", include_bytes!(concat!("../assets/glyphes/", $dossier, "/dpad.png"))),
            ("l1", include_bytes!(concat!("../assets/glyphes/", $dossier, "/l1.png"))),
            ("r1", include_bytes!(concat!("../assets/glyphes/", $dossier, "/r1.png"))),
            ("l2", include_bytes!(concat!("../assets/glyphes/", $dossier, "/l2.png"))),
            ("r2", include_bytes!(concat!("../assets/glyphes/", $dossier, "/r2.png"))),
            ("start", include_bytes!(concat!("../assets/glyphes/", $dossier, "/start.png"))),
            ("select", include_bytes!(concat!("../assets/glyphes/", $dossier, "/select.png"))),
        ]
    };
}

const GLYPHES_PS: [(&str, &[u8]); 11] = jeu_glyphes!("ps");
const GLYPHES_XBOX: [(&str, &[u8]); 11] = jeu_glyphes!("xbox");

/// Décode les glyphes d'une famille. Un PNG illisible est simplement absent :
/// l'aide retombe sur son libellé texte, jamais sur un trou.
fn charger_glyphes(famille: bool) -> Vec<(&'static str, Icone)> {
    let jeu: &[(&'static str, &'static [u8])] = if famille {
        &GLYPHES_PS
    } else {
        &GLYPHES_XBOX
    };
    jeu.iter()
        .filter_map(|(nom, donnees)| lire_png_depuis(donnees).map(|ic| (*nom, ic)))
        .collect()
}

/// Nom d'icône déclaré par le `.desktop` (Konsole -> utilities-terminal) :
/// la plupart des applis KDE ne portent pas un icône du même nom que leur
/// desktopFileName.
fn icone_du_desktop(nom: &str) -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let nom = nom.trim_end_matches(".desktop");
    let racines = [
        format!("{home}/.local/share/applications"),
        "/var/lib/flatpak/exports/share/applications".to_string(),
        format!("{home}/.local/share/flatpak/exports/share/applications"),
        "/usr/share/applications".to_string(),
        "/usr/local/share/applications".to_string(),
    ];
    for r in &racines {
        let p = std::path::PathBuf::from(format!("{r}/{nom}.desktop"));
        let Ok(txt) = std::fs::read_to_string(&p) else {
            continue;
        };
        for ligne in txt.lines() {
            if let Some(v) = ligne.strip_prefix("Icon=") {
                let v = v.trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// Icône d'une fenêtre : fichier du thème, SVG rastérisé une fois en cache.
fn charger_icone(desktop: &str, class: &str, legende: &str) -> Option<Icone> {
    let mut noms: Vec<String> = Vec::new();
    for n in [desktop, class] {
        if !n.is_empty() {
            let n = n.trim_end_matches(".desktop");
            noms.push(n.to_string());
            noms.push(n.to_lowercase());
        }
    }
    // repli : premier mot de la légende (jeux Wine, émulateurs)
    if let Some(mot) = legende.split([' ', ':', '-']).next() {
        if mot.len() > 2 {
            noms.push(mot.to_lowercase());
        }
    }
    // le nom déclaré par le .desktop passe en premier quand il existe
    let mut tous: Vec<String> = Vec::new();
    for n in &noms {
        if let Some(ic) = icone_du_desktop(n) {
            if !tous.contains(&ic) {
                tous.push(ic);
            }
        }
    }
    tous.extend(noms);

    for nom in tous {
        let Some(src) = chercher_icone(&nom) else {
            continue;
        };
        // PNG lisible tel quel, sinon rastérisation : se fier à l'extension
        // rate les SVG sans extension (icône ES-DE)
        if let Some(ic) = lire_png(&src) {
            return Some(ic);
        }
        {
            let cache = std::env::var("HOME").ok().map(|h| {
                std::path::PathBuf::from(h).join(".cache/opencode/icons")
            })?;
            let _ = std::fs::create_dir_all(&cache);
            let nom_sur = nom.replace('/', "_");
            let dest = cache.join(format!("{nom_sur}.png"));
            if !dest.is_file()
                && std::process::Command::new("/usr/bin/magick")
                    .args([
                        "-background",
                        "none",
                        &src.to_string_lossy(),
                        "-resize",
                        "64x64",
                        &dest.to_string_lossy(),
                    ])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                    != true
            {
                continue;
            }
            if let Some(ic) = lire_png(&dest) {
                return Some(ic);
            }
        }
    }
    None
}

/// Chemin d'un script KWin livré à côté du binaire (`kwin/`).
fn chemin_kwin(nom: &str) -> Option<String> {
    if let Ok(dir) = std::env::var("KWIN_SCRIPTS") {
        return Some(format!("{dir}/{nom}"));
    }
    // le binaire vit dans gpad/target/release : on remonte jusqu'au
    // premier ancêtre qui contient kwin/<script> (robuste au profil de build)
    let exe = std::env::current_exe().ok()?;
    for ancetre in exe.ancestors().skip(1).take(5) {
        let candidat = ancetre.join("kwin").join(nom);
        if candidat.is_file() {
            return Some(candidat.to_string_lossy().to_string());
        }
    }
    None
}

/// Copie d'un script KWin où `__BUS__` devient le nom de service de cette
/// instance (`org.gablue.Win.p<pid>`). Deux overlays peuvent ainsi tourner en
/// même temps sans se voler leurs scripts ni leur service. L'interface D-Bus
/// n'est PAS touchée : elle reste `org.gablue.Win` pour toutes les instances.
fn script_instance(nom: &str, bus: &str) -> Option<String> {
    let src = chemin_kwin(nom)?;
    let txt = std::fs::read_to_string(&src).ok()?;
    let dest = format!(
        "/tmp/opencode/{}-{}.js",
        nom.trim_end_matches(".js"),
        std::process::id()
    );
    // Le dossier est en tmpfs, donc absent après chaque démarrage : sans le
    // créer, l'écriture échouait **en silence** et le service D-Bus restait
    // sans le moindre `Info` (aucune fenêtre connue, et le panneau tombait
    // dans la grâce de 600 ms en montrant ACTIONS avant APPLICATIONS —
    // vécu gen1 20/11/2026, `/tmp/opencode` né seulement au premier
    // `lister.js`).
    if let Err(e) = std::fs::create_dir_all("/tmp/opencode") {
        eprintln!("scripts KWin: /tmp/opencode inaccessible: {e}");
        return None;
    }
    if let Err(e) = std::fs::write(&dest, txt.replace("__BUS__", bus)) {
        eprintln!("scripts KWin: ecriture {dest}: {e}");
        return None;
    }
    Some(dest)
}

/// Copies jetables de scripts KWin (`/tmp/opencode/<nom>-<pid>.js`). Un overlay
/// tué sans passer par sa sortie propre (SIGKILL, banc) en laisse derrière lui :
/// on enlève au démarrage celles dont le **pid n'existe plus**. Jamais celles
/// d'une instance vivante — deux overlays coexistent (gpad-trigger + banc).
fn nettoyer_scripts_temp() {
    let Ok(dir) = std::fs::read_dir("/tmp/opencode") else {
        return;
    };
    for e in dir.flatten() {
        let nom = e.file_name();
        let Some(nom) = nom.to_str() else { continue };
        if !nom.ends_with(".js") {
            continue;
        }
        if !(nom.starts_with("wininfo-")
            || nom.starts_with("lister-")
            || nom.starts_with("kwin-activer-"))
        {
            continue;
        }
        let Some(pid) = nom
            .trim_end_matches(".js")
            .rsplit('-')
            .next()
            .and_then(|s| s.parse::<i32>().ok())
        else {
            continue;
        };
        if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Délai maximum d'une commande au démon de gate.
const GATE_TIMEOUT: Duration = Duration::from_millis(500);

/// Envoie une commande au démon gpad-gate. Une connexion par commande : le démon
/// traite un message par connexion, et ça survit à un redémarrage du démon.
/// Échec silencieux (socket absente) : l'overlay doit rester utilisable seul.
///
/// Le `connect` est borné à `GATE_TIMEOUT` : sur une file d'attente saturée
/// (démon bloqué par un client muet), `UnixStream::connect` attend
/// indéfiniment. L'overlay restait alors figé avec le grab evdev en main, la
/// surface retirée, et Home ne répondait plus du tout (vécu 18/11/2026) : une
/// commande perdue vaut mieux qu'un panneau qui ne se ferme jamais.
fn gate_cmd(sock: &str, msg: &str) -> bool {
    use std::os::unix::net::UnixStream;
    let (tx, rx) = std::sync::mpsc::channel();
    let (sock, ligne) = (sock.to_string(), format!("{msg}\n"));
    std::thread::spawn(move || {
        let ok = match UnixStream::connect(&sock) {
            Ok(mut s) => s.write_all(ligne.as_bytes()).is_ok(),
            Err(_) => false,
        };
        let _ = tx.send(ok);
    });
    rx.recv_timeout(GATE_TIMEOUT).unwrap_or(false)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Helper de scan Bluetooth (`gpad --bt-scan --manual|--auto --state <f>`) :
    // aucun Wayland, aucun grab, sort quand une manette est connectée ou
    // qu'il est arrêté. Lancé par gpad-trigger (auto) ou le menu (manuel).
    if args.iter().any(|a| a == "--bt-scan") {
        let manuel = args.iter().any(|a| a == "--manual");
        let chemin = arg_value(&args, "--state")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(btscan::chemin_etat);
        std::process::exit(btscan::executer_scan(manuel, &chemin));
    }

    // Banc de rendu du clavier : aucun Wayland, aucune fenêtre, aucun grab —
    // mesure le coût d'une image (c'est lui qui fait saccader le déplacement).
    if args.iter().any(|a| a == "--bench-clavier") {
        let (layout, variant) = clavier::layout_session();
        let rangees = clavier::charger(&layout, &variant).expect("keymap");
        let mut c = clavier::Clavier::neuf(rangees, &layout, &variant, (2560, 1440));
        let police = charger_police();
        let (pw, ph) = c.taille();
        let (w, h) = (pw as usize, ph as usize);
        let mut px = vec![0u32; w * h];
        // `--dump-clavier <préfixe>` : écrit les deux pages en PPM (P6) pour
        // l'inspection visuelle — le panneau est un buffer ARGB opaque, donc
        // le dump ne dépend d'aucun compositeur.
        let dump = arg_value(&args, "--dump-clavier");
        let n = 40;
        // les deux pages : la couche NAV doit coûter le même prix et garder la
        // même taille de tampon (surface = panneau)
        for page in [false, true] {
            c.page_nav(page);
            let t = Instant::now();
            for _ in 0..n {
                let mut cv = Canvas {
                    px: &mut px,
                    w,
                    h,
                    police: police.as_ref(),
                    ox: 0,
                    clip: None,
                };
                cv.px.fill(0);
                c.dessiner(&mut cv);
            }
            let (pw2, ph2) = c.taille();
            println!(
                "BENCH page {} panneau {:.2} ms | {pw2}x{ph2} dans {w}x{h}",
                if page { "NAV" } else { "lettres" },
                t.elapsed().as_secs_f64() * 1000.0 / n as f64
            );
            if let Some(prefixe) = &dump {
                let chemin = format!("{prefixe}{}.ppm", if page { "-nav" } else { "" });
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                for p in &px {
                    // ARGB prémultiplié → RVB (le fond est opaque en pratique)
                    ppm.extend_from_slice(&[
                        ((p >> 16) & 0xff) as u8,
                        ((p >> 8) & 0xff) as u8,
                        (p & 0xff) as u8,
                    ]);
                }
                let _ = std::fs::write(&chemin, ppm);
                println!("DUMP {chemin}");
            }
        }
        let t = Instant::now();
        for _ in 0..n {
            px.fill(0);
        }
        let vide = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("BENCH surface videe {vide:.2} ms");
        return;
    }

    let auto_close: Option<Duration> = arg_value(&args, "--seconds")
        .and_then(|s| s.parse::<u64>().ok())
        .map(Duration::from_secs);

    let conn = Connection::connect_to_env().expect("connexion wayland");
    let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry");
    let qh: QueueHandle<App> = queue.handle();

    let mut app = App::new(qh.clone());
    // deux overlays peuvent tourner (gpad-trigger + banc) : nom de service et
    // scripts KWin propres à ce processus
    app.bus = format!("org.gablue.Win.p{}", std::process::id());
    app.inst = std::process::id().to_string();

    // Mode résident : la surface est mappée une seule fois (transparente, hors
    // écran) et le déclencheur ouvre/ferme par `--ipc`. Plus d'`exec` ni
    // d'animation KWin à chaque Home (vécu 19/11/2026 : ~470 ms perçus).
    // Le socket n'est créé qu'au premier `configure` (`demarrer_ipc`) : son
    // existence signifie donc « panneau prêt », et un `open` ne peut pas
    // arriver sur une surface qui n'a pas encore de taille.
    app.resident = args.iter().any(|a| a == "--resident");
    app.visible = !app.resident;
    if app.resident {
        match arg_value(&args, "--ipc") {
            Some(chemin) => app.ipc_attente = Some(chemin),
            None => eprintln!("--resident sans --ipc : aucune commande possible"),
        }
    }

    // style : --style > PAD_STYLE (banc) > fichier (choix fait dans REGLAGES)
    // > **MODERNE** (défaut). Un nom inconnu retombe sur RETRO, jamais d'échec.
    let style_nom = arg_value(&args, "--style")
        .or_else(|| std::env::var("PAD_STYLE").ok())
        .or_else(lire_style)
        .unwrap_or_else(|| "moderne".to_string());
    app.style_idx = style_normalise(&style_nom);
    app.th = theme_pour(app.style_idx);

    let compositor: wl_compositor::WlCompositor =
        globals.bind(&qh, 4..=6, ()).expect("wl_compositor");
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).expect("wl_shm");
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals
        .bind(&qh, 1..=4, ())
        .expect("zwlr_layer_shell_v1");
    app.shm = Some(shm);
    app.compositor = Some(compositor);
    app.layer_shell = Some(layer_shell);
    // déchets des instances tuées brutalement (mesure : 40+ copies)
    nettoyer_scripts_temp();

    let fullscreen = args.iter().any(|a| a == "--fullscreen");
    // Overlay d'attente du mode jeu (`gpad --attente <fichier d'état>`), sans
    // grab ni menu : carte discrète affichant l'état du scan Bluetooth.
    let attente = arg_value(&args, "--attente");
    if let Some(chemin) = &attente {
        app.attente = true;
        app.attente_chemin = Some(std::path::PathBuf::from(chemin));
        app.scan_vu_at = Instant::now() - Duration::from_secs(1);
    }
    // Home maintenu : menu système, petit cadre au centre de l'écran
    app.console = attente.is_none() && args.iter().any(|a| a == "--console");
    if let Some(v) = std::env::var("PAD_FONDU_MS").ok().and_then(|v| v.parse().ok()) {
        app.fondu_ms = v; // banc : ralentir le fondu pour le mesurer
    }
    app.side = !fullscreen && !app.console && attente.is_none();
    app.panel_w = arg_value(&args, "--width")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(480);
    app.test_margin = arg_value(&args, "--test-margin")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0);
    if let Some(v) = arg_value(&args, "--idle").and_then(|v| v.parse::<u64>().ok()) {
        app.inactivite = Duration::from_secs(v);
    }
    app.slide_ms = arg_value(&args, "--slide-ms")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0); // 0 = valeurs par défaut (180 entrée / 140 sortie)

    // Écran du panneau : celui qui a le focus (double écran). Le nom d'une
    // sortie n'arrive qu'après un aller-retour, et la surface est liée à son
    // écran dès sa création : on résout donc AVANT.
    lier_sorties(&globals, &qh);
    let _ = queue.roundtrip(&mut app);
    let nom_ecran = KBus::nouveau().and_then(|k| k.ecran_focus());
    if let Some(n) = &nom_ecran {
        app.ecran = n.clone();
        println!("ECRAN {n}");
    }
    let sortie = nom_ecran.and_then(|n| app.sorties.get(&n).cloned());
    app.creer_surface(sortie.as_ref());

    // La police ne sert qu'au premier dessin (après le `configure`) : la
    // charger ici laisse KWin préparer la surface en parallèle — ~15 ms
    // mesurés de gagnés avant que le panneau puisse paraître.
    app.police = if app.style_idx == 1 { charger_police() } else { None };
    println!(
        "STYLE {} ({}) police={}",
        STYLE_OPTS[app.style_idx],
        STYLE_KEYS[app.style_idx],
        if app.police.is_some() { "ttf" } else { "bitmap" }
    );

    if let Ok(seat) = globals.bind::<wl_seat::WlSeat, _, _>(&qh, 1..=9, ()) {
        let _kb = seat.get_keyboard(&qh, ());
    }

    // résident : aucune manette au démarrage, le node arrive avec `open`.
    // `--clavier` non plus : il grabbe SON node, pas la première manette venue
    // (sinon un banc volerait la manette de l'utilisateur).
    let pad = if app.resident
        || app.attente
        || args.iter().any(|a| a == "--no-grab" || a == "--clavier")
    {
        None
    } else {
        arg_value(&args, "--grab").or_else(find_pad_event)
    };
    if let Some(p) = pad {
        app.detecter_manette(&p);
        app.grab_pad(&p);
    } else if !app.resident && !app.attente && args.iter().all(|a| a != "--clavier") {
        eprintln!("aucune manette trouvée (aucun grab)");
    }

    // Clavier virtuel direct : `--clavier` seul prend la manette détectée,
    // `--clavier /dev/input/eventN` impose le node (banc, ou plusieurs
    // manettes). Un seul usage par processus (il quitte à la fermeture).
    if let Some(node) = arg_optionnel(&args, "--clavier") {
        let node = node
            .or_else(find_pad_event)
            .unwrap_or_else(|| {
                eprintln!("clavier : aucune manette (donner un node : --clavier /dev/input/eventN)");
                std::process::exit(1);
            });
        app.visible = false;
        app.ouvrir_clavier(&node);
        if !app.kbd_ouvert {
            eprintln!("clavier : ouverture impossible sur {node}, sortie");
            std::process::exit(1);
        }
    }

    // Gate BPF : on déclare les nodes à couper, puis on l'ouvrira à l'affichage.
    // banc d'essai : vérifier la résolution d'icône sans fenêtre
    if let Ok(nom) = std::env::var("PAD_ICONE_TEST") {
        let ic = charger_icone(&nom, "", "");
        println!("ICONE test {nom} -> {}", if ic.is_some() { "trouvee" } else { "aucune" });
    }

    // Fenêtre active : service D-Bus (le script KWin pousse dedans) + script.
    // Sans KWin joignable, l'overlay reste utilisable (en-tête vide).
    if !app.console
        && !app.attente
        && !args.iter().any(|a| a == "--no-kwin")
        && std::env::var("PAD_NO_KWIN").is_err()
    {
        if let Some(kbus) = KBus::nouveau() {
            app.win_etat = demarrer_wininfo(&app.bus);
            if app.win_etat.is_none() {
                eprintln!("wininfo: service indisponible (nom déjà pris ?)");
            }
            if let Some(chemin) = script_instance("wininfo.js", &app.bus) {
                // Le tout premier `loadScript` au démarrage n'exécute pas
                // toujours le script (observé : id rendu, `isScriptLoaded`
                // vrai, aucun `Info`). On vérifie donc qu'un push arrive et on
                // réessaie sous un nom neuf : la preuve est l'état, pas le
                // code de retour de D-Bus.
                for essai in 1..=3 {
                    let plugin = format!("gablue-wininfo-{}-{essai}", app.inst);
                    app.plugins.push(plugin.clone());
                    let ok = kbus.demarrer_wininfo(&chemin, &plugin);
                    println!("KWIN info={} (essai {essai})", if ok { "active" } else { "refusee" });
                    if !ok {
                        continue;
                    }
                    let t0 = Instant::now();
                    let mut recu = false;
                    while t0.elapsed() < Duration::from_millis(250) {
                        if let Some(st) = &app.win_etat {
                            if let Ok(p) = st.lock() {
                                recu = p.recu;
                            }
                        }
                        if recu {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    if recu {
                        break;
                    }
                    eprintln!("kwin: script d'info muet, nouvelle tentative");
                    let _ = kbus.decharger(&plugin);
                }
            }
            app.kbus = Some(kbus);
        } else {
            eprintln!("kwin: session D-Bus injoignable");
        }
    }

    if let Some(gs) = arg_value(&args, "--gate") {
        if app.resident {
            // les cibles arrivent avec chaque `open` (les dev_t changent à
            // chaque reconnexion) : rien à poser maintenant
            println!("GATE socket={gs} (resident)");
            app.gate_sock = Some(gs);
        } else {
            let targets = arg_values(&args, "--gate-target");
            // liste repartie de zéro : le démon peut tourner depuis le boot, et
            // les dev_t changent à chaque reconnexion (sinon les emplacements de
            // cibles s'épuisent au fil des sessions).
            gate_cmd(&gs, "clear");
            let mut ok = 0;
            for t in &targets {
                if gate_cmd(&gs, &format!("target {t}")) {
                    ok += 1;
                } else {
                    eprintln!("gate: cible ignorée {t}");
                }
            }
            println!("GATE socket={gs} cibles={ok}/{}", targets.len());
            app.gate_sock = Some(gs);
            app.gate_nodes = ok;
            app.dirty = true;
        }
    }

    // SIGTERM/SIGINT (gpad-trigger, Ctrl-C, session) : on ferme proprement, donc
    // on prévient le gate. Sans ça, une sortie brutale laisse les manettes coupées.
    unsafe {
        let h: extern "C" fn(libc::c_int) = sur_signal;
        libc::signal(libc::SIGTERM, h as usize);
        libc::signal(libc::SIGINT, h as usize);
    }

    let mut focus_force = false;
    if attente.is_none() {
        app.applis = vec![
            // l'en-tête de fenêtre est présent sur cette page aussi
            Entree::Fenetre,
            Entree::Appli("GLAUNCHER"),
            Entree::Appli("EMULATIONSTATION"),
            Entree::Appli("STEAM"),
            Entree::Appli("YOUTUBE"),
            Entree::Appli("GABLUE TV"),
        ];
        if jellyfin_installe() {
            app.applis.push(Entree::Appli("JELLYFIN"));
        }
        println!(
            "APPLIS {}",
            app.applis.iter().filter(|e| matches!(e, Entree::Appli(_))).count()
        );

        // icônes des applis : préchargées (rastériser pendant le dessin fait sauter
        // le panneau), une seule fois par desktop
        let applis: Vec<Entree> = app.applis.clone();
        for e in applis {
            if let Entree::Appli(nom) = e {
                let d = desktop_appli(nom);
                let cle = format!("{d}|");
                if !app.icones.contains_key(&cle) {
                    let ic = charger_icone(d, "", nom);
                    println!(
                        "ICONE appli {nom} -> {}",
                        if ic.is_some() { "trouvee" } else { "aucune" }
                    );
                    app.icones.insert(cle, ic);
                }
            }
        }

        app.refresh_mangohud();
        app.refresh_volume();
        app.refresh_vrr();
        app.refresh_booster();
        // `--focus` (Home+bas) impose sa ligne : ne pas la déplacer ensuite
        // focus_force est déclaré hors du bloc (utilisé après)
        if let Some(f) = arg_value(&args, "--focus") {
            // combo Home+haut/bas : le panneau s'ouvre dans la bonne CATÉGORIE,
            // avec la ligne déjà choisie (les réglages ont quitté la page
            // « RÉGLAGES » à plat pour les sous-menus)
            let cible = match f.as_str() {
                // ligne d'une CATÉGORIE (Some) ou de l'ACCUEIL (None) : le volume
                // et la bascule ont quitté les catégories le 24/11/2026
                "fps" => Some((Some(Cat::Affichage), Entree::Fps)),
                "mango" => Some((Some(Cat::Affichage), Entree::Mango)),
                "volume" => Some((None, Entree::Volume)),
                // section CAPTURE (enregistreur / replay) : banc visuel
                "capture" => Some((Some(Cat::Capture), Entree::Qualite)),
                // sélecteur jeu ⇄ app compagne (banc : GPAD_BASCULE_DEMO=1)
                "bascule" => Some((None, Entree::Basculer)),
                // dernière ligne de la catégorie la plus longue : vérifie le bas
                // de liste (défilement)
                "fin" => Some((Some(Cat::Capture), Entree::AutoReplay)),
                _ => None,
            };
            if f == "manettes" {
                // page d'appairage Bluetooth manuel (banc : `--focus manettes`)
                app.entrer_manettes();
                println!("FOCUS manettes");
                focus_force = true;
            } else if f == "reseau" {
                // page réseau filaire / Wi-Fi (banc : `--focus reseau`)
                app.entrer_reseau();
                println!("FOCUS reseau");
                focus_force = true;
            } else if f == "audio" {
                // page audio : sorties, entrées, applications (banc `--focus audio`)
                app.entrer_audio();
                println!("FOCUS audio");
                focus_force = true;
            } else if f == "accueil" {
                // menu des catégories : la page d'ouverture est imposée, sinon la
                // boucle bascule sur APPLICATIONS faute de fenêtre active
                app.page = Page::Accueil;
                app.selected = 0;
                app.status = "MENU: CATEGORIES".to_string();
                println!("FOCUS accueil");
                app.dirty = true;
                focus_force = true;
            } else if let Some((cat, c)) = cible {
                match cat {
                    Some(cat) => app.entrer_categorie(cat),
                    None => {
                        // ligne de l'accueil : les flux et la bascule sont relus
                        // avant de construire la liste, sinon la ligne visée
                        // n'existe pas encore
                        app.refresh_bascule();
                        app.refresh_sons();
                        app.maj_accueil();
                    }
                }
                if let Some(i) = app.liste().iter().position(|e| *e == c) {
                    app.selected = i;
                }
                app.refresh_mangohud();
                app.refresh_volume();
                println!("FOCUS {f}");
                app.status = format!("{}: GAUCHE/DROITE", c.nom());
                app.dirty = true;
                focus_force = true;
            }
        }

    }
    app.off = if app.side { app.panel_w } else { 0 };
    // La page d'ouverture se décide dans la boucle : l'info de fenêtre arrive
    // par D-Bus APRÈS le démarrage (constaté : `WIN` 100 ms après le lancement),
    // décider ici ouvrait `APPLICATIONS` alors qu'une fenêtre était active.
    app.focus_impose = focus_force;
    app.depart = Instant::now();
    // le bloc d'info de fenêtre vient de tenter son chargement : une minute
    // avant de réessayer depuis la boucle (résident caché)
    app.kwin_retry_at = Some(Instant::now() + Duration::from_secs(60));

    if app.console {
        // menu système (`--console`, touche Home) : la veille d'abord — c'est
        // la seule action réversible — puis les sorties. Les jeux sont fermés
        // avec « tout fermer » avant toute action système.
        app.accueil = menu_systeme(app.session_console, app.pad_bt.is_some(), false, false);
        app.selected = 0;
        app.dirty = true;
        println!("CONSOLE items={}", app.accueil.len());
    }

    println!("GPAD_UP");
    let _ = std::io::stdout().flush();

    // le panneau est affiché : on coupe hidraw/js des manettes
    if let Some(gs) = app.gate_sock.clone() {
        if gate_cmd(&gs, "open") {
            app.gate_on = true;
            app.dirty = true;
            println!("GATE open");
        } else {
            eprintln!("gate: open refusé (démon absent ?)");
        }
    }

    let start = Instant::now();
    while app.running {
        if ARRET_DEMANDE.load(std::sync::atomic::Ordering::Relaxed) {
            println!("SIGNAL -> fermeture");
            ARRET_DEMANDE.store(false, std::sync::atomic::Ordering::Relaxed);
            // SIGTERM = quitter, même en résident (sinon le service systemd
            // attendrait son TimeoutStopSec puis SIGKILL). Caché : sortie
            // immédiate ; visible : glissement de sortie puis sortie.
            app.quitter = true;
            if app.scan_actif {
                // Sortie de session/overlay : couper le scan manuel et son
                // helper sans attendre un geste utilisateur.
                app.arreter_scan_manuel();
            }
            if app.attente {
                app.reprendre_vrr();
                app.running = false;
            } else if app.visible {
                app.request_close();
            } else {
                app.reprendre_vrr();
                app.running = false;
            }
        }
        if let Some(d) = auto_close {
            if start.elapsed() > d {
                println!("CLOSE (timeout)");
                app.request_close();
                if !app.side {
                    break;
                }
                // laisse le glissement de sortie se terminer (et REDESSINE :
                // le décalage est appliqué au dessin, pas à la surface)
                while app.anim.is_some() {
                    app.tick_anim();
                    if app.dirty {
                        app.draw();
                        let _ = conn.flush();
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
                app.running = false;
                break;
            }
        }

        // traite ce qui est déjà arrivé, puis vide la file sortante
        if let Err(e) = queue.dispatch_pending(&mut app) {
            eprintln!("dispatch: {e}");
            break;
        }
        let _ = conn.flush();

        // multiplexage : fd manette + fd wayland + socket du déclencheur,
        // jamais de roundtrip bloquant
        let guard = conn.prepare_read();
        let pad_fd = app.pad.as_ref().map(|f| f.as_raw_fd());
        let ipc_fd = app.ipc.as_ref().map(|l| l.as_raw_fd());
        let mut fds = [
            libc::pollfd {
                fd: pad_fd.unwrap_or(-1),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: guard.as_ref().map(|g| g.connection_fd().as_raw_fd()).unwrap_or(-1),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: ipc_fd.unwrap_or(-1),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // timeout court pendant l'animation : ~120 Hz pour un glissement fluide.
        // Résident caché : rien à relire, on dort presque — mais 1 s, pas -1 :
        // `signal()` installe SA_RESTART, donc `poll(-1)` serait REPRIS après
        // SIGTERM et le processus ne sortirait jamais (mesuré).
        let timeout_ms = if app.kbd_ouvert {
            // répétition ou déplacement en cours : 8 ms (le mouvement est
            // calculé par tour, pas à l'arrivée des évènements) ; sinon 100 ms
            if app.clavier_anime() || app.clavier_bouge() { 8 } else { 100 }
        } else if app.resident && !app.visible {
            1000
        } else if app.anim.is_some() || app.pdep.is_some() || app.fondu.is_some() {
            8
        } else {
            100
        };
        unsafe { libc::poll(fds.as_mut_ptr(), 3, timeout_ms) };

        if fds[0].revents & libc::POLLIN != 0 {
            app.pump_pad();
        }
        if fds[2].revents & libc::POLLIN != 0 {
            app.lire_ipc();
        }
        // Enfants de `lancer_script` (vrr.sh, gpad-mouse, captures, scripts) :
        // sans `wait`, chaque lancement laissait un zombie dans /proc. Et un
        // `gpad-mouse` zombie restait vu « ACTIF » par le scan du panneau
        // (le processus est mort, son /proc vit), donc le mode souris semblait
        // allumé sans effet (constaté le 25/11/2026).
        loop {
            let pid = unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) };
            if pid <= 0 {
                break;
            }
        }
        // scan Bluetooth : état relu (menu manuel ou overlay d'attente)
        if app.attente {
            app.rafraichir_attente();
        } else {
            app.rafraichir_scan();
        }
        // page MANETTES : évènements BlueZ des fils de fond (scan, inventaire,
        // actions) — drainés même caché pour relâcher un verrou de scan arrêté
        app.rafraichir_manettes();
        // page RESEAU : évènements nmcli des fils de fond (instantanés, actions)
        app.rafraichir_reseau();
        // page AUDIO : relue une fois par seconde tant qu'elle est visible
        // (pactl est rapide ; les flux applicatifs changent seuls)
        if app.visible
            && !app.attente
            && matches!(app.page, Page::Audio | Page::AudioAppli)
            && app.last_scan.elapsed() > Duration::from_millis(1000)
        {
            app.rafraichir_audio();
        }
        // maintien de Home : vérifié à chaque tour (poll 100 ms au repos)
        app.surveiller_home();
        app.surveiller_inactivite();
        app.tick_clavier();
        app.verifier_saisie_clavier();
        if let Some(g) = guard {
            if fds[1].revents != 0 {
                let _ = g.read();
            }
        }
        // Traiter TOUT DE SUITE les événements lus : le `dispatch_pending` de
        // tête de boucle passe après le `poll` suivant, donc le tout premier
        // `configure` n'était vu qu'au tour d'après — 100 ms de `poll` au
        // repos entre les deux, mesurées au banc (configure à 57 ms, entrée
        // traitée à 160 ms). Le panneau les voit maintenant à ~60 ms.
        if let Err(e) = queue.dispatch_pending(&mut app) {
            eprintln!("dispatch (frais): {e}");
            break;
        }
        // glissement / fondu d'entrée, une seule fois, dès que la surface est
        // configurée — et AVANT la première image, sinon le fondu serait déjà
        // terminé quand le menu paraît (wayland + script KWin + icônes prennent
        // bien plus que 160 ms : constaté, « ça ne fait pas la fondue »)
        if app.configured && !app.slid_in {
            app.slid_in = true;
            if app.attente {
                // Carte d'attente : visible tout de suite, sans fondu ni
                // glissement (elle ne prend pas le focus et n'est pas un menu).
                app.opacite = 1.0;
                app.off = 0;
                app.dirty = true;
            } else if app.resident || app.kbd_ouvert {
                // Première (et unique) mise à l'écran : transparente et hors
                // écran. KWin anime cette ouverture une fois, invisible ; les
                // `open` suivants ne remappent rien et n'attendent donc plus
                // son animation. Le clavier a sa propre surface : le panneau
                // ne doit jamais apparaître au démarrage.
                app.opacite = 0.0;
                app.off = app.panel_w;
                // AU BUREAU, aucune image n'est envoyée : une image
                // entièrement transparente n'est pas libérée par Plasma (voir
                // `cacher`), donc la surface reste NON MAPPÉE jusqu'au premier
                // `open` — la première image visible est alors opaque et
                // arrive tout de suite.
                app.dirty = app.console || app.kbd_ouvert;
                if !app.resident && !app.kbd_ouvert {
                    app.suspendre_vrr();
                }
                if app.resident {
                    app.demarrer_ipc();
                    println!(
                        "RESIDENT pret ({})",
                        if app.ipc.is_some() { "ipc" } else { "sans ipc" }
                    );
                }
            } else if app.side {
                // Panneau latéral jetable (repli sans résident, vue `--focus`).
                // Contenu DÈS la première image, opaque : une image
                // entièrement transparente ne serait pas rendue par Plasma et
                // le panneau resterait invisible (mesuré le 25/11/2026). On
                // laisse donc `ENTREE_SLIVER` px du bord visibles, puis le
                // panneau glisse depuis la droite (même départ que le
                // résident, voir `ouvrir`).
                app.opacite = 1.0;
                app.off = app.panel_w - ENTREE_SLIVER;
                app.dirty = true;
                app.slide(app.off, 0, 200);
                println!("SLIDE IN (glissement depuis la droite)");
            } else {
                app.opacite = 0.0;
                app.fondu = Some(Fondu {
                    start: Instant::now(),
                    // entrée un peu plus lente que la sortie : à 160 ms la
                    // montée ne durait que ~100 ms à l'écran, donc invisible
                    // (mesuré à l'enregistrement 60 fps)
                    dur: Duration::from_millis(app.fondu_ms + 380),
                    de: 0.0,
                    vers: 1.0,
                });
                println!("FONDU IN");
            }
        }
        if app.anim.is_some() {
            app.tick_anim();
        }
        app.tick_page();
        app.tick_fondu();
        if app.closing && app.anim.is_none() && app.fondu.is_none() {
            if app.resident && !app.quitter {
                // on ne quitte pas : surface hors écran et transparente,
                // manette rendue, à l'écoute de la prochaine commande
                app.cacher();
            } else {
                app.reprendre_vrr();
                app.running = false;
            }
        }

        // fenêtre active : relue à chaque tour (poll 100 ms) pour que le nom
        // reste juste même si le panneau est ouvert longtemps — inutile tant
        // que le panneau résident est caché
        let mut fenetre_changee = false;
        if app.visible && !app.attente {
            if let Some(st) = &app.win_etat {
                if let Ok(p) = st.lock() {
                    if p.info != app.win {
                        app.win = p.info.clone();
                        app.dirty = true;
                        fenetre_changee = true;
                        println!(
                            "WIN pid={} fs={} uuid={} {} | {}",
                            app.win.pid,
                            app.win.fullscreen,
                            app.win.uuid,
                            app.win.caption,
                            app.win.class
                        );
                    }
                }
            }
        }
        // jeu lancé par glauncher : logo, nom et icône suivent la fenêtre active
        if fenetre_changee {
            app.rafraichir_jeu();
            // la ligne de fermeture nomme l'appli compagne active (FERMER
            // YOUTUBE…) : elle suit aussi le changement de fenêtre
            app.maj_accueil();
        }
        // la page APPLIS suit l'état : GLAUNCHER disparaît pendant une partie
        if app.visible && !app.attente {
            app.maj_applis();
        }
        // Résident caché sans le moindre `Info` reçu : on retente le script,
        // une fois par minute. KWin redémarré ou premier chargement raté
        // laissait sinon le panneau aveugle (en-tête vide, page d'ouverture
        // APPLICATIONS) jusqu'à la fin de la session. Caché, ça ne se voit pas.
        if app.resident && !app.visible && !app.info_fraiche() {
            let due = app.kwin_retry_at.map_or(true, |t| Instant::now() >= t);
            if due {
                app.kwin_retry_at = Some(Instant::now() + Duration::from_secs(60));
                app.relancer_wininfo();
            }
        }
        // Page d'ouverture, décidée **une fois** que l'info de fenêtre est
        // arrivée (D-Bus, donc après le démarrage) ou après une grâce de
        // 600 ms : fenêtre active -> ACTIONS avec le curseur sur son nom ;
        // aucune fenêtre -> APPLICATIONS, la page ACTIONS n'aurait aucune cible.
        // En résident, pas de grâce : le script pousse depuis le démarrage de
        // la session, attendre ne servirait qu'à montrer la page ACTIONS par
        // défaut (le panneau est déjà visible) avant de basculer.
        if !app.page_initiale && app.configured && !app.attente {
            let decide = app.recu_info()
                || app.resident
                || app.depart.elapsed() >= Duration::from_millis(600);
            if decide {
                app.page_initiale = true;
                // Session console : la décision est prise à l'ouverture
                // (`curseur_console`), et `index_entete()` y vaudrait `None`
                // (pas d'en-tête) donc `unwrap_or(0)` retombait sur `FERMER`.
                if !app.console && !app.session_console && !app.focus_impose {
                    if !app.a_fenetre() {
                        app.page = Page::Applis;
                        app.selected = app.premier_action();
                        app.status = "MENU: APPLICATIONS".to_string();
                        println!("PAGE APPLIS (aucune fenetre)");
                    } else {
                        app.selected = app.index_entete().unwrap_or(0);
                    }
                }
                app.dirty = true;
            }
        }

        if app.visible && !app.attente && app.last_scan.elapsed() > Duration::from_millis(1000) {
            app.refresh_recorder();
            // ces états changent hors du panneau : sans `dirty`, l'affichage
            // garde l'ancienne valeur (le mode replay restait « ARRET »
            // alors qu'il tournait)
            let souris = processus_actif(&nom_binaire("MOUSE", "gpad-mouse"));
            if souris != app.mouse_active {
                app.mouse_active = souris;
                app.dirty = true;
            }
            let replay = capture::etat().is_some_and(|e| e.replay);
            // le script démarre/arrête en quelques dixièmes de seconde (bip,
            // flatpak, SIGINT) : tant que l'état demandé n'est pas arrivé, la
            // passe ne le contredit pas, sinon la ligne affichait « ARRET »
            // une demi-seconde avant de repasser « ACTIF »
            let attente = app
                .replay_attente
                .is_some_and(|limite| Instant::now() < limite);
            if replay != app.replay_active {
                if !attente {
                    app.replay_active = replay;
                    app.maj_accueil();
                    app.replay_attente = None;
                    app.dirty = true;
                }
            } else {
                app.replay_attente = None;
            }
            // le visuel du jeu peut arriver dans le cache après le lancement :
            // relu ici, une fois par seconde, comme les autres états hors pad
            app.rafraichir_jeu();
            app.last_scan = Instant::now();
        }
        if app.dirty {
            app.draw();
            let _ = conn.flush();
        }
        if app.kbd_bouge {
            let _ = conn.flush();
            app.kbd_bouge = false;
        }
        // clavier virtuel : surface et tampons distincts du panneau
        if app.kbd_dirty {
            app.draw_clavier();
            let _ = conn.flush();
        }
        // Réglages relus APRÈS la première image : `pactl` et les scripts
        // prennent quelques dizaines de ms, qu'on ne veut pas payer avant que
        // le panneau paraisse. Le redessin qui suit est invisible (même
        // contenu, valeurs à jour).
        if app.a_rafraichir && app.visible && !app.attente {
            app.a_rafraichir = false;
            app.refresh_mangohud();
            app.refresh_volume();
            app.refresh_vrr();
            app.refresh_booster();
            // jeu et application compagne ouverts : la bascule apparaît en tête
            // de l'accueil, et les volumes du jeu / de l'app sont des lignes de
            // l'accueil (plus une catégorie SON depuis le 24/11/2026). Relu
            // après la première image, comme le reste (`lister.js` prend
            // jusqu'à 400 ms).
            app.rafraichir_jeu();
            app.refresh_bascule();
            app.refresh_sons();
            app.maj_accueil();
            app.dirty = true;
        }
    }

    app.release_pad();
    // le script KWin part avec le panneau (sinon son QTimer continuerait)
    if let Some(k) = &app.kbus {
        for nom in &app.plugins {
            k.decharger(nom);
        }
    }
    // le panneau est fermé : on rend les manettes
    if let Some(gs) = app.gate_sock.clone() {
        gate_cmd(&gs, "close");
        println!("GATE closed");
    }
    // socket du déclencheur : on ne laisse pas de fichier mort dans
    // $XDG_RUNTIME_DIR (chaque redémarrage du service en créerait un)
    if let Some(p) = app.ipc_path.take() {
        let _ = std::fs::remove_file(&p);
    }
    for b in app.buffers.drain(..) {
        unsafe { libc::munmap(b.ptr as *mut libc::c_void, b.len) };
        b.buffer.destroy();
    }
    if let Some(l) = app.layer.take() {
        l.destroy();
    }
    if let Some(s) = app.wl_surface.take() {
        s.destroy();
    }
    let _ = conn.flush();

    // Combinaison demandée depuis le panneau : on agit SEULEMENT maintenant,
    // surface détruite — sinon le menu se filmerait dans l'enregistrement.
    // (En résident, c'est `cacher()` qui s'en charge, à la fermeture.)
    app.executer_apres();

    // Filet de sécurité : ne jamais laisser un helper de scan manuel tourner
    // après la sortie de l'overlay (le PDEATHSIG couvre déjà le cas brutal).
    if app.scan_actif {
        app.arreter_scan_manuel();
    }
    app.arreter_manettes();

    println!("GPAD_DOWN");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dossier jetable par test (aucune variable d'environnement touchée : les
    /// tests peuvent tourner en parallèle).
    fn bac(nom: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gpad-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Le fichier d'autologin peut EXISTER sans armer quoi que ce soit :
    /// l'écran de connexion voulu s'écrit avec `User=` vide (il écrase
    /// l'autologin de `99-plasma-setup.conf`). Seul un compte renseigné fait
    /// qu'une déconnexion relancerait la même session — et donc qu'il faut
    /// passer par le helper `greeter` au lieu d'une déconnexion polie.
    #[test]
    fn autologin_arme_seulement_avec_un_compte() {
        let dir = bac("autologin");
        let vide = dir.join("vide.conf");
        std::fs::write(&vide, "[Autologin]\nUser=\nRelogin=false\n").unwrap();
        assert!(!autologin_arme_dans(&vide));
        let arme = dir.join("arme.conf");
        std::fs::write(&arme, "[Autologin]\nUser=gab\nSession=plasma.desktop\n").unwrap();
        assert!(autologin_arme_dans(&arme));
        assert!(!autologin_arme_dans(&dir.join("absent.conf")));
    }

    /// La bascule ne doit pas seulement activer : le plein écran du jeu est
    /// retiré en allant vers l'app, remis en revenant (sinon l'app reste
    /// derrière la fenêtre plein écran, et l'écran semble revenir au jeu).
    #[test]
    fn bascule_pilote_le_plein_ecran_du_jeu() {
        let vers_app = script_bascule("{jeu}", "{app}", false);
        assert!(vers_app.contains("w.fullScreen = false"));
        assert_eq!(vers_app.matches("workspace.activeWindow = w").count(), 1);
        assert!(vers_app.contains("\"{app}\""));
        // le jeu passe en icône : sans ça un jeu XWayland garde l'écran et
        // reprend le focus aussitôt (signalé le 25/11/2026)
        assert!(vers_app.contains("w.minimized = true"));

        let vers_jeu = script_bascule("{jeu}", "{app}", true);
        assert!(vers_jeu.contains("w.fullScreen = true"));
        assert!(!vers_jeu.contains("w.fullScreen = false"));
        assert!(vers_jeu.contains("w.minimized = false"));
    }

    /// La sourdine du jeu ne touche que ses flux : l'application compagne
    /// (dont le nom peut contenir celui du jeu) et la musique de fond gardent
    /// leur son quand on passe à l'app.
    #[test]
    fn sourdine_limitee_aux_flux_du_jeu() {
        let flux = |index: u32, pid: i32, nom: &str| audio::Flux {
            index,
            pid,
            nom: nom.to_string(),
            pourcent: 80,
            mute: false,
            sink: 0,
        };
        let liste = vec![
            flux(10, 500, "MarioKart64Recompiled"),
            flux(11, 501, "tvqt"),
            flux(12, 900, "mpv"),
        ];
        // fenêtre du jeu = 500 : son arbre ne contient que lui, et aucune
        // publication n'est connue ici — les deux autres restent intacts
        let retenus: Vec<u32> = fluxs_du_jeu(&[], 500, &liste)
            .iter()
            .map(|f| f.index)
            .collect();
        assert_eq!(retenus, vec![10]);
    }

    /// `VOLUME APP` : le flux d'une application compagne se reconnaît à son
    /// **PID**. Gablue TV (`tvqt`) joue par un `mpv` enfant et PipeWire publie
    /// `application.name = "mpv"` : aucune chaîne de `est_compagne` n'y figure,
    /// donc la ligne manquait alors que la vidéo sonnait (vécu gen1 29/11/2026).
    #[test]
    fn volume_app_par_pid() {
        let mut tv = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let mut enfant = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let flux = |index: u32, pid: i32, nom: &str| audio::Flux {
            index,
            pid,
            nom: nom.to_string(),
            pourcent: 80,
            mute: false,
            sink: 0,
        };
        let fenetre = Fenetre {
            caption: "Gablue TV".to_string(),
            class: "gablue-tv".to_string(),
            pid: tv.id() as i32,
            ..Fenetre::default()
        };
        let liste = vec![
            flux(1, std::process::id() as i32, "plasmashell"),
            flux(2, tv.id() as i32, "mpv"),
            flux(3, enfant.id() as i32, "mpv"),
        ];
        assert_eq!(flux_app(&liste, &fenetre).map(|f| f.index), Some(2));
        // un enfant de la fenêtre (tvqt → mpv) lui appartient aussi
        let par_enfant = Fenetre {
            pid: enfant.id() as i32,
            ..Fenetre::default()
        };
        assert_eq!(flux_app(&liste, &par_enfant).map(|f| f.index), Some(3));
        // repli par nom quand la fenêtre de l'app n'est pas connue
        let inconnue = Fenetre {
            pid: pid_mort(),
            ..Fenetre::default()
        };
        assert_eq!(
            flux_app(&[flux(4, 900, "VacuumTube")], &inconnue).map(|f| f.index),
            Some(4)
        );
        // un flux étranger n'est pas pris pour l'app
        assert!(flux_app(&[flux(5, std::process::id() as i32, "plasmashell")], &inconnue).is_none());
        for p in [&mut tv, &mut enfant] {
            let _ = p.kill();
            let _ = p.wait();
        }
    }

    fn pid_mort() -> i32 {
        let mut enfant = std::process::Command::new("/bin/true").spawn().unwrap();
        let pid = enfant.id() as i32;
        enfant.wait().unwrap();
        pid
    }

    /// Un groupe `setsid` : deux processus **frères** dans une session neuve,
    /// distincte de celle du banc — la situation réelle d'une session de jeu,
    /// où le lanceur, le jeu et les outils partagent une même session sans
    /// descendre les uns des autres.
    struct Groupe {
        /// PID publié (le premier `sleep`), candidat « jeu »
        pere: i32,
        /// PID d'un processus étranger, même session, hors de son arbre
        etranger: i32,
        /// meneur de session (le shell, remplacé par `sleep` via `exec`)
        enfant: std::process::Child,
    }

    impl Groupe {
        fn arreter(mut self) {
            let _ = self.enfant.kill();
            let _ = self.enfant.wait();
            // SAFETY : on tue des processus de notre propre groupe de test
            unsafe {
                libc::kill(self.pere, libc::SIGKILL);
                libc::kill(self.etranger, libc::SIGKILL);
            }
        }
    }

    fn groupe_setsid() -> Groupe {
        use std::io::BufRead;
        let mut enfant = std::process::Command::new("/usr/bin/setsid")
            .args([
                "/bin/sh",
                "-c",
                "sleep 30 & echo $!; sleep 30 & echo $!; exec sleep 30",
            ])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut lignes = std::io::BufReader::new(enfant.stdout.take().unwrap()).lines();
        let lire_pid = |lignes: &mut std::io::Lines<std::io::BufReader<std::process::ChildStdout>>| {
            lignes
                .next()
                .expect("pid annoncé")
                .unwrap()
                .trim()
                .parse::<i32>()
                .unwrap()
        };
        let pere = lire_pid(&mut lignes);
        let etranger = lire_pid(&mut lignes);
        Groupe {
            pere,
            etranger,
            enfant,
        }
    }

    /// Une fenêtre réelle sans titre (Project Midas) n'est pas « aucune
    /// fenêtre » : l'info KWin n'est vide que quand le script rejette la
    /// fenêtre active. Sans ça, l'overlay annonçait « AUCUNE FENETRE » et
    /// s'ouvrait sur APPLICATIONS pendant une partie de .lgp.
    #[test]
    fn fenetre_sans_titre_n_est_pas_absente() {
        assert!(!fenetre_annoncee("", ""), "script KWin : aucun candidat");
        assert!(fenetre_annoncee("", "ProjectMidas"), "titre vide, classe présente");
        assert!(fenetre_annoncee("Celeste", ""), "titre seul (classe vide)");
        assert!(fenetre_annoncee("Celeste", "steam_proton"));

        let sans_titre = Fenetre {
            caption: String::new(),
            class: "ProjectMidas".to_string(),
            ..Fenetre::default()
        };
        assert_eq!(sans_titre.titre(), "ProjectMidas", "la classe sert de nom");
        let titree = Fenetre {
            caption: "Conker BFD: Reloaded".to_string(),
            class: "ConkerBFDReloaded".to_string(),
            ..Fenetre::default()
        };
        assert_eq!(titree.titre(), "Conker BFD: Reloaded");
    }

    /// Contrat de `running.txt` : le slug, les PID vivants seulement, et le
    /// chemin du logo tel qu'il est publié. Un PID mort (launcher tué en pleine
    /// partie) ne doit jamais désigner un jeu.
    #[test]
    fn running_txt_lu_et_pid_mort_ecarte() {
        let dir = bac("running");
        let fichier = dir.join("running.txt");
        let moi = std::process::id() as i32;
        let mort = pid_mort();

        std::fs::write(
            &fichier,
            format!(
                "slug=celeste\nnom=Celeste\npids={moi},{mort}\nlogo=/tmp/x.png\nicone=/tmp/i.png\n"
            ),
        )
        .unwrap();
        let jeu = lire_jeu(&fichier, &dir).expect("fichier lisible");
        assert_eq!(jeu.slug, "celeste");
        assert_eq!(jeu.nom, "Celeste", "nom affiché du paquet");
        assert_eq!(jeu.paquet, "", "glauncher ne publie pas de paquet");
        assert_eq!(jeu.pids, vec![moi], "un PID mort est écarté");
        assert_eq!(jeu.logo, "/tmp/x.png");
        assert_eq!(jeu.icone, "/tmp/i.png", "icône du paquet, pas de la fenêtre");

        std::fs::write(&fichier, format!("slug=hades\npids={mort}\n")).unwrap();
        assert!(
            lire_jeu(&fichier, &dir).is_none(),
            "aucun PID vivant = pas de jeu, donc pas de logo"
        );

        std::fs::remove_file(&fichier).unwrap();
        assert!(lire_jeu(&fichier, &dir).is_none(), "fichier absent = pas de jeu");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Le lien par environnement : les lanceurs nomment le paquet dans
    /// l'environnement du jeu, seule trace qui survit au reparentage à systemd
    /// et au `setsid` des jeux à launcher interne (Sonic Superstars).
    #[test]
    fn paquet_lu_dans_environ() {
        let brut = b"PATH=/usr/bin\0GWINE_WGP_FILE=/jeux/Sonic Superstars.wgp\0HOME=/home/x\0";
        assert_eq!(
            paquet_dans_environ(brut).as_deref(),
            Some("/jeux/Sonic Superstars.wgp")
        );
        assert_eq!(
            paquet_dans_environ(b"LGPACK_FILE=/jeux/Zelda.lgp\0").as_deref(),
            Some("/jeux/Zelda.lgp"),
            "lgplaunch exporte LGPACK_FILE"
        );
        assert_eq!(
            paquet_dans_environ(b"GWINE_WGP_FILE=\0LGPACK_FILE=\0"),
            None,
            "une valeur vide ne désigne aucun paquet"
        );
        assert_eq!(
            paquet_dans_environ(b"GWINE_WGP_FILEX=/x\0"),
            None,
            "la clé se compare entière, pas par préfixe"
        );
    }

    /// gwine/lgplaunch ne publient que le paquet (`nom=` + `paquet=` + `pids=`) :
    /// le slug en vient, et les visuels sont retrouvés dans le cache — y compris
    /// quand ils arrivent **après** le lancement (`glauncher --art` en fond), la
    /// publication n'étant relue qu'une fois par seconde.
    #[test]
    fn paquet_publie_donne_slug_et_visuels() {
        let dir = bac("paquet");
        let fichier = dir.join("running.txt");
        let moi = std::process::id() as i32;
        std::fs::write(
            &fichier,
            format!(
                "nom=Croc 2 Kingdom of the Gobbos\n\
                 paquet=/home/gab/Windows/Games/Croc 2 Kingdom of the Gobbos.wgp\n\
                 pids={moi}\n"
            ),
        )
        .unwrap();

        let jeu = lire_jeu(&fichier, &dir).expect("fichier lisible");
        assert_eq!(jeu.slug, "croc-2-kingdom-of-the-gobbos", "slug du paquet");
        assert_eq!(jeu.nom, "Croc 2 Kingdom of the Gobbos");
        assert_eq!(
            jeu.paquet,
            "/home/gab/Windows/Games/Croc 2 Kingdom of the Gobbos.wgp",
            "le paquet est gardé pour le lien par environnement"
        );
        assert_eq!(jeu.logo, "", "visuel absent du cache = aucun logo");
        assert_eq!(jeu.icone, "");

        // le téléchargement arrive dans le cache : la relecture le voit
        std::fs::create_dir_all(dir.join("assets/logos")).unwrap();
        std::fs::write(
            dir.join("assets/logos/croc-2-kingdom-of-the-gobbos.png"),
            b"png",
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("pack-icons")).unwrap();
        std::fs::write(
            dir.join("pack-icons/croc-2-kingdom-of-the-gobbos.png"),
            b"png",
        )
        .unwrap();
        let jeu = lire_jeu(&fichier, &dir).expect("fichier lisible");
        assert!(
            jeu.logo.ends_with("assets/logos/croc-2-kingdom-of-the-gobbos.png"),
            "logo: {}",
            jeu.logo
        );
        assert!(
            jeu.icone.ends_with("pack-icons/croc-2-kingdom-of-the-gobbos.png"),
            "icône: {}",
            jeu.icone
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Les visuels suivent le **jeu SteamGridDB** (`assets/identities.txt`,
    /// partagé par Syncthing), pas le nom du paquet : deux `.wgp`/`.lgp` du
    /// même jeu dont les noms diffèrent tombent sur les mêmes fichiers. Un
    /// paquet jamais identifié garde son slug.
    #[test]
    fn visuels_nommes_d_apres_le_jeu() {
        let dir = bac("identites");
        std::fs::create_dir_all(dir.join("assets/logos")).unwrap();
        std::fs::create_dir_all(dir.join("assets/icons")).unwrap();
        std::fs::create_dir_all(dir.join("pack-icons")).unwrap();
        // identification apprise par le launcher (id + nom après tabulation)
        std::fs::write(
            dir.join("assets/identities.txt"),
            "# identification SteamGridDB : slug=<id>\t<nom>\ncroc-2-fr=1234\tCroc 2\nsans-nom=5678\n",
        )
        .unwrap();
        std::fs::write(dir.join("assets/logos/1234-croc-2.png"), b"png").unwrap();
        std::fs::write(dir.join("assets/icons/5678.png"), b"png").unwrap();

        assert_eq!(cle_visuels(&dir, "croc-2-fr"), "1234-croc-2");
        assert_eq!(cle_visuels(&dir, "sans-nom"), "5678", "id seul si le nom manque");
        assert_eq!(
            cle_visuels(&dir, "mon-homebrew"),
            "mon-homebrew",
            "jamais identifié : le paquet"
        );

        // deux paquets du même jeu : même clé, donc même logo
        assert_eq!(
            visuel_png(&dir, "logos", &cle_visuels(&dir, "croc-2-fr")),
            dir.join("assets/logos/1234-croc-2.png").display().to_string()
        );
        assert_eq!(
            icone_png(&dir, &cle_visuels(&dir, "sans-nom"), "sans-nom"),
            dir.join("assets/icons/5678.png").display().to_string(),
            "un visuel rangé sous l'id seul est retrouvé"
        );
        // icône extraite du paquet : dernier recours, propre à la machine
        std::fs::write(dir.join("pack-icons/mon-homebrew.png"), b"png").unwrap();
        assert_eq!(
            icone_png(&dir, &cle_visuels(&dir, "mon-homebrew"), "mon-homebrew"),
            dir.join("pack-icons/mon-homebrew.png").display().to_string()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Le nom d'un paquet suit la même règle que le launcher (sinon les visuels
    /// du cache ne seraient jamais retrouvés).
    #[test]
    fn slug_identique_au_launcher() {
        assert_eq!(slugify("Skyward Odyssey"), "skyward-odyssey");
        assert_eq!(slugify("  Conker's BFD!! "), "conker-s-bfd");
        assert_eq!(slugify("Pokémon Écarlate"), "pokémon-écarlate");
        assert_eq!(
            nom_paquet("/home/gab/Windows/Games/Croc 2 Kingdom of the Gobbos.wgp"),
            "Croc 2 Kingdom of the Gobbos"
        );
    }

    /// Le lien par descendance : la fenêtre d'un jeu natif est un enfant du
    /// lanceur publié. Un processus étranger ne doit pas matcher.
    #[test]
    fn fenetre_descendante_du_lanceur() {
        let mut enfant = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let jeu = JeuActif {
            slug: "celeste".to_string(),
            nom: "Celeste".to_string(),
            pids: vec![std::process::id() as i32],
            ..JeuActif::default()
        };
        let trouve = jeu_de(&[jeu.clone()], enfant.id() as i32).expect("descendant publié");
        assert_eq!(trouve.slug, "celeste");

        let inconnu = JeuActif {
            pids: vec![pid_mort()],
            ..JeuActif::default()
        };
        assert!(
            jeu_de(&[inconnu], enfant.id() as i32).is_none(),
            "un PID qui n'est ni publié ni descendant ne désigne aucun jeu"
        );
        let _ = enfant.kill();
        let _ = enfant.wait();
    }

    /// Les deux publications sont lues, et la fenêtre active retrouve **son**
    /// jeu par le PID : la publication dont le PID est mort (launcher tué) est
    /// écartée, et les visuels viennent du paquet.
    #[test]
    fn deux_publications_et_lien_par_pid() {
        let cache = bac("sources-cache");
        let runtime = bac("sources-rt");
        let lanceurs = runtime.join("gablue");
        std::fs::create_dir_all(&lanceurs).unwrap();

        // glauncher : un jeu qui n'est plus là
        std::fs::write(
            cache.join("running.txt"),
            format!("slug=autre\nnom=Autre\npids={}\n", pid_mort()),
        )
        .unwrap();

        // gwine/lgplaunch : le paquet, avec le PID d'un vrai processus fils
        let mut enfant = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        std::fs::write(
            lanceurs.join("running.txt"),
            format!(
                "nom=Croc 2 Kingdom of the Gobbos\n\
                 paquet=/home/gab/Windows/Games/Croc 2 Kingdom of the Gobbos.wgp\n\
                 pids={}\n",
                enfant.id()
            ),
        )
        .unwrap();
        std::fs::create_dir_all(cache.join("assets/logos")).unwrap();
        std::fs::write(
            cache.join("assets/logos/croc-2-kingdom-of-the-gobbos.png"),
            b"png",
        )
        .unwrap();

        // SAFETY : seuls ce test lit ces deux variables (les autres passent le
        // cache en argument)
        unsafe {
            std::env::set_var("GLAUNCHER_CACHE", &cache);
            std::env::set_var("XDG_RUNTIME_DIR", &runtime);
        }
        let jeux = lire_jeux_actifs();
        assert_eq!(jeux.len(), 1, "la publication au PID mort est écartée");
        let jeu = jeu_de(&jeux, enfant.id() as i32).expect("enfant publié");
        assert_eq!(jeu.slug, "croc-2-kingdom-of-the-gobbos");
        assert!(
            jeu.logo.ends_with("assets/logos/croc-2-kingdom-of-the-gobbos.png"),
            "logo: {}",
            jeu.logo
        );
        assert!(
            jeu_de(&jeux, std::process::id() as i32).is_none(),
            "la fenêtre d'une autre application n'est pas ce jeu"
        );
        unsafe {
            std::env::remove_var("GLAUNCHER_CACHE");
            std::env::remove_var("XDG_RUNTIME_DIR");
        }

        let _ = enfant.kill();
        let _ = enfant.wait();
        let _ = std::fs::remove_dir_all(&cache);
        let _ = std::fs::remove_dir_all(&runtime);
    }

    /// Le même jeu publié deux fois (glauncher écrit `slug=`, gwine/lgplaunch
    /// écrivent `paquet=`) se reconnaît dans les deux sens : paquet d'abord,
    /// slug ensuite, PID en dernier recours.
    #[test]
    fn meme_jeu_par_paquet_puis_slug_puis_pid() {
        let paquet = JeuActif {
            slug: "celeste".to_string(),
            paquet: "/jeux/Celeste.wgp".to_string(),
            pids: vec![10],
            ..JeuActif::default()
        };
        assert!(meme_jeu(
            &paquet,
            &JeuActif {
                slug: "autre".to_string(),
                paquet: "/jeux/Celeste.wgp".to_string(),
                pids: vec![20],
                ..JeuActif::default()
            }
        ));
        assert!(
            meme_jeu(
                &paquet,
                &JeuActif {
                    slug: "celeste".to_string(),
                    ..JeuActif::default()
                }
            ),
            "même slug (publication glauncher sans paquet)"
        );
        assert!(
            meme_jeu(
                &paquet,
                &JeuActif {
                    pids: vec![30, 10],
                    ..JeuActif::default()
                }
            ),
            "repli sur les PID"
        );
        assert!(!meme_jeu(
            &paquet,
            &JeuActif {
                slug: "zelda".to_string(),
                paquet: "/jeux/Zelda.wgp".to_string(),
                pids: vec![40],
                ..JeuActif::default()
            }
        ));
    }

    /// Vécu gen1 29/11/2026 (DQ7 via gwine) : le processus qui émet le son est
    /// reparenté à systemd, il n'est ni publié ni descendant des PID du
    /// lanceur. Seul le lien par environnement le rattache au jeu ; sans lui
    /// `VOLUME JEU` et `BASCULE` restaient vides alors que le flux existait.
    #[test]
    fn flux_du_jeu_reparente_par_wine() {
        // lanceur publié + un processus étranger **dans sa session** (la
        // musique du launcher, en console, vit avec le jeu)
        let groupe = groupe_setsid();
        // `echo pret` avant l'`exec` : on ne lit `/proc/<pid>/environ` qu'une
        // fois l'`exec` fait (après `spawn`, l'environnement du fils peut
        // encore être vide — instabilité vue une fois sur trois)
        let mut wine = std::process::Command::new("/bin/sh")
            .args(["-c", "echo pret; exec sleep 30"])
            .env("GWINE_WGP_FILE", "/jeux/DRAGON QUEST VII Reimagined.wgp")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        {
            use std::io::BufRead;
            let mut lignes =
                std::io::BufReader::new(wine.stdout.take().unwrap()).lines();
            assert_eq!(lignes.next().unwrap().unwrap().trim(), "pret");
        }
        let jeu = JeuActif {
            slug: "dragon-quest-vii-reimagined".to_string(),
            nom: "DRAGON QUEST VII Reimagined".to_string(),
            paquet: "/jeux/DRAGON QUEST VII Reimagined.wgp".to_string(),
            pids: vec![groupe.pere],
            ..JeuActif::default()
        };
        let flux = |index: u32, pid: i32, nom: &str| audio::Flux {
            index,
            pid,
            nom: nom.to_string(),
            pourcent: 100,
            mute: false,
            sink: 0,
        };
        // l'app compagne en tête : elle doit être écartée au profit du jeu
        let liste = vec![
            flux(225, wine.id() as i32, "VacuumTube"),
            flux(224, wine.id() as i32, "DRAGON QUEST VII Reimagined"),
            flux(226, groupe.etranger, "mpv"),
        ];
        let trouve =
            flux_jeu_actif(&[jeu.clone()], &jeu, &liste).expect("flux du jeu reparenté");
        assert_eq!(
            trouve.index, 224,
            "le flux du jeu, ni l'app compagne ni la musique du lanceur"
        );

        // le processus étranger partage la session du lanceur : le lien par
        // session ne doit PAS le rattacher au jeu (sinon la musique du menu
        // passerait pour le son du jeu)
        assert!(
            flux_jeu_actif(
                &[jeu.clone()],
                &jeu,
                &[flux(227, groupe.etranger, "gwine")]
            )
            .is_none(),
            "un flux de la même session que le lanceur n'est pas le jeu"
        );
        // et un flux du lanceur publié (lien par PID) reste reconnu
        assert_eq!(
            flux_jeu_actif(
                &[jeu.clone()],
                &jeu,
                &[flux(228, groupe.pere, "gwine")]
            )
            .map(|f| f.index),
            Some(228)
        );
        let _ = wine.kill();
        let _ = wine.wait();
        groupe.arreter();
    }

    /// Le lien par **session** ne vaut que pour la fenêtre active : en session
    /// console, glauncher, le jeu et les outils partagent la même session. Une
    /// liste (fenêtres, flux) doit s'en tenir aux liens PID / descendance /
    /// environnement — sinon `BASCULE` désigne glauncher comme jeu (mesuré au
    /// banc gen1 le 29/11/2026 : `BASCULE jeu=Some("glauncher")`).
    #[test]
    fn lien_par_session_reserve_a_la_fenetre_active() {
        let groupe = groupe_setsid();
        let jeu = JeuActif {
            slug: "celeste".to_string(),
            pids: vec![groupe.pere],
            ..JeuActif::default()
        };
        assert!(
            jeu_de(&[jeu.clone()], groupe.etranger).is_some(),
            "fenêtre active : la session rattache (repli historique)"
        );
        assert!(
            jeu_de_liens(&[jeu], groupe.etranger, false).is_none(),
            "liste : la session ne rattache pas un processus étranger"
        );
        groupe.arreter();
    }

    /// L'étiquette d'une capture suit la **dernière vraie fenêtre** : le nom
    /// du jeu seulement s'il était devant. Cas de la demande (29/11/2026) : un
    /// jeu tourne, l'utilisateur regarde une appli, la capture ne doit pas
    /// être étiquetée avec le nom du jeu.
    #[test]
    fn etiquette_selon_la_derniere_fenetre() {
        let moi = std::process::id() as i32;
        let jeu = JeuActif {
            slug: "celeste".to_string(),
            pids: vec![moi],
            ..JeuActif::default()
        };
        let fenetre = |pid: i32| WinInfo {
            caption: "x".to_string(),
            class: "x".to_string(),
            pid,
            ..WinInfo::default()
        };
        assert_eq!(etiquette_de(None, &[jeu.clone()]), "inconnu");
        assert_eq!(etiquette_de(Some(&fenetre(0)), &[jeu.clone()]), "inconnu");
        assert_eq!(etiquette_de(Some(&fenetre(moi)), &[jeu.clone()]), "jeu");
        // un processus vivant étranger au jeu : c'est l'appli qui est devant
        // (le parent du test, jamais descendant de lui)
        let parent = std::os::unix::process::parent_id() as i32;
        assert!(parent > 1, "pid parent utilisable");
        assert_eq!(
            etiquette_de(Some(&fenetre(parent)), &[jeu.clone()]),
            "autre"
        );
        // plus aucun jeu publié (partie terminée) : aucune étiquette
        assert_eq!(etiquette_de(Some(&fenetre(moi)), &[]), "autre");
    }

    /// gwine lancé sur un `.exe` seul ne publie pas de paquet : le nom sert de
    /// base, l'overlay montre le nom du programme et cherche son icône dans le
    /// cache (rien d'inventé si elle n'y est pas).
    #[test]
    fn exe_seul_sans_paquet() {
        let dir = bac("exe-seul");
        let fichier = dir.join("running.txt");
        let moi = std::process::id() as i32;
        std::fs::write(
            &fichier,
            format!("nom=Croc2\npids={moi}\n"),
        )
        .unwrap();
        let jeu = lire_jeu(&fichier, &dir).expect("nom publié");
        assert_eq!(jeu.slug, "croc2");
        assert_eq!(jeu.nom, "Croc2");
        assert_eq!(jeu.logo, "", "aucun visuel inventé");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// La session se lit dans `/proc/<pid>/stat` : c'est le repli qui rattache
    /// une fenêtre Wine reparentée à systemd au sandbox qui l'a lancée.
    #[test]
    fn session_lue_dans_proc() {
        let moi = std::process::id() as i32;
        let session = session_of(moi).expect("session du processus courant");
        assert!(session > 0, "session {session}");
        assert_eq!(session_of(1), Some(1), "systemd ouvre la session 1");

        let mut enfant = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        assert_eq!(
            session_of(enfant.id() as i32),
            Some(session),
            "un enfant direct reste dans notre session"
        );
        let _ = enfant.kill();
        let _ = enfant.wait();
    }

    /// Une seule pression physique = une seule frappe : un rapport dupliqué
    /// (deux `value 1` sans relâchement) et un rebond de membrane (deux
    /// impulsions à quelques ms) sont jetés, un vrai double appui passe.
    /// Sans ça, un appui sur l'en-tête ouvrait la page FENÊTRE puis armait
    /// FERMER du même geste (confirmation déjà affichée, constaté à l'usage).
    #[test]
    fn une_pression_physique_une_seule_frappe() {
        let (mut tenues, mut derniere) = ([false; 0x140], None);
        let t0 = Instant::now();
        let sud = BTN_SOUTH;

        // appui simple : accepté
        assert_eq!(
            frappe_nouvelle(&mut tenues, &mut derniere, sud, 1, t0),
            Frappe::Neuve
        );
        // rapport dupliqué, sans relâchement : jeté
        assert_eq!(
            frappe_nouvelle(&mut tenues, &mut derniere, sud, 1, t0),
            Frappe::DejaTenue
        );
        // relâchement : toujours retenu
        assert_eq!(
            frappe_nouvelle(&mut tenues, &mut derniere, sud, 0, t0),
            Frappe::Neuve
        );
        // rebond : 20 ms après, jeté (et le relâchement qui suit est retenu)
        let t1 = t0 + Duration::from_millis(20);
        assert_eq!(
            frappe_nouvelle(&mut tenues, &mut derniere, sud, 1, t1),
            Frappe::Rebond
        );
        assert_eq!(
            frappe_nouvelle(&mut tenues, &mut derniere, sud, 0, t1),
            Frappe::Neuve
        );
        // vrai double appui (au-delà de la fenêtre) : accepté
        let t2 = t0 + Duration::from_millis(FRAPPE_MIN_MS + 20);
        assert_eq!(
            frappe_nouvelle(&mut tenues, &mut derniere, sud, 1, t2),
            Frappe::Neuve
        );
        // un AUTRE bouton n'est pas concerné par la fenêtre du premier
        let t3 = t0 + Duration::from_millis(FRAPPE_MIN_MS / 2);
        assert_eq!(
            frappe_nouvelle(&mut tenues, &mut derniere, BTN_EAST, 1, t3),
            Frappe::Neuve
        );
        // l'autorépétition (`value 2`) n'est jamais une frappe à jeter ici
        assert_eq!(
            frappe_nouvelle(&mut tenues, &mut derniere, sud, 2, t3),
            Frappe::Neuve
        );
    }

    /// L'accueil mêle les **gestes du quotidien** (à plat) et trois catégories
    /// de réglages : une catégorie ne reste que si elle porte au moins trois
    /// lignes propres (un sous-menu pour un geste = un appui perdu).
    #[test]
    fn accueil_gestes_puis_categories() {
        let accueil = accueil_items(Dispo::default());
        // l'en-tête de fenêtre est en tête de l'accueil comme des catégories
        assert_eq!(accueil.first(), Some(&Entree::Fenetre));
        for geste in [
            Entree::Action("MODE SOURIS"),
            Entree::Action("CLAVIER VIRTUEL"),
            Entree::Volume,
            Entree::Action("CAPTURE ECRAN"),
            Entree::Action("ENREGISTRER UNE VIDEO"),
            Entree::Action("ACTIVER LE REPLAY"),
        ] {
            assert!(accueil.contains(&geste), "{geste:?} doit être sur l'accueil");
        }
        let cats: Vec<Cat> = accueil
            .iter()
            .filter_map(|e| match e {
                Entree::SousMenu(_, cat) => Some(*cat),
                _ => None,
            })
            .collect();
        assert_eq!(
            cats,
            vec![Cat::Affichage, Cat::Capture],
            "deux catégories, dans cet ordre (SYSTEME vit dans le menu Home)"
        );
        for cat in &cats {
            let items = cat.entrees(Dispo::default());
            assert_eq!(
                items.first(),
                Some(&Entree::Fenetre),
                "{cat:?} doit commencer par l'en-tête de fenêtre"
            );
            assert!(
                items.len() >= 3,
                "{cat:?} : moins de trois lignes, elle n'a pas à être une page"
            );
            assert!(!cat.nom().is_empty(), "{cat:?} sans libellé");
            assert!(
                items
                    .iter()
                    .all(|e| e.selectionnable() || matches!(e, Entree::Titre(_))),
                "{cat:?} : une ligne non sélectionnable"
            );
            // un séparateur ne peut pas être en tête : la page s'ouvre sur
            // une ligne réglable
            assert!(!matches!(items.first(), Some(Entree::Titre(_))));
        }
        // une entrée de l'accueil n'apparaît qu'une fois : le retour depuis une
        // catégorie retrouve son libellé, et deux « FERMER » se contrediraient
        let mut noms: Vec<&str> = accueil.iter().map(|e| e.nom()).collect();
        let total = noms.len();
        noms.sort();
        noms.dedup();
        assert_eq!(noms.len(), total, "ligne en double sur l'accueil");
    }

    /// Casse de phrase (thème MODERNE) : un mot composé ne reste plus en
    /// capitales. « OPTIONS D'AFFICHAGE » sortait « Options d'AFFICHAGE » — le
    /// mot n'était pas « entièrement alphabétique » à cause de l'apostrophe, et
    /// le filtre le laissait tel quel (signalé le 25/11/2026).
    #[test]
    fn casse_de_phrase_des_mots_composes() {
        assert_eq!(joli("OPTIONS D'AFFICHAGE"), "Options d'affichage");
        assert_eq!(joli("OPTIONS DE CAPTURE"), "Options de capture");
        // sigles, unités et glyphes de manette intacts
        assert_eq!(joli("FPS MAX"), "FPS max");
        assert_eq!(joli("MM:SS"), "MM:SS");
        assert_eq!(joli("A: OUVRIR"), "A: Ouvrir");
    }

    /// La page CAPTURE sépare la vidéo des captures d'écran, et le replay
    /// automatique est écrit en toutes lettres (demandé le 25/11/2026).
    #[test]
    fn capture_separe_video_et_image() {
        let items = Cat::Capture.entrees(Dispo::default());
        let pos = |e: Entree| items.iter().position(|x| *x == e).expect("ligne absente");
        assert!(pos(Entree::Titre("VIDEO")) < pos(Entree::Qualite));
        assert!(pos(Entree::AutoReplay) < pos(Entree::Titre("IMAGE")));
        assert!(pos(Entree::Titre("IMAGE")) < pos(Entree::ShotFormat));
        assert_eq!(Entree::AutoReplay.nom(), "REPLAY AUTOMATIQUE");
        assert!(!Entree::Titre("IMAGE").selectionnable());
    }

    /// Les libellés des deux lignes contextuelles : la fermeture dit ce
    /// qu'elle ferme, la bascule dit où elle va (demandé le 29/11/2026).
    #[test]
    fn libelles_contextuels() {
        assert_eq!(libelle_fermer(true), "FERMER LE JEU");
        assert_eq!(libelle_fermer(false), "FERMER L'APPLICATION");
        assert_eq!(libelle_bascule(false), "BASCULER SUR L'APPLICATION");
        assert_eq!(libelle_bascule(true), "BASCULER SUR LE JEU");
    }

    /// Les **lanceurs de jeux** (GLAUNCHER, ES-DE) disparaissent de la page
    /// APPLIS pendant une partie (écran noir / partie interrompue sinon,
    /// signalé le 29/11/2026), reviennent une seule fois — et l'appel est
    /// idempotent, sinon les lignes étaient réinsérées à chaque passe.
    #[test]
    fn lanceurs_masques_pendant_une_partie() {
        let base = || {
            vec![
                Entree::Fenetre,
                Entree::Appli("GLAUNCHER"),
                Entree::Appli("EMULATIONSTATION"),
                Entree::Appli("STEAM"),
                Entree::Appli("YOUTUBE"),
            ]
        };
        let mut liste = base();
        assert!(applis_selon_jeu(&mut liste, true), "retirés au lancement");
        assert_eq!(
            liste,
            vec![Entree::Fenetre, Entree::Appli("YOUTUBE")],
            "les trois lanceurs sont partis"
        );
        assert!(!applis_selon_jeu(&mut liste, true), "idempotent");
        assert!(applis_selon_jeu(&mut liste, false), "remis à la fin du jeu");
        assert_eq!(liste, base(), "une seule fois, à leurs places");
        assert!(!applis_selon_jeu(&mut liste, false), "idempotent");
    }

    /// Seuls la bibliothèque, le frontend d'émulation et Steam sont des
    /// **lanceurs de jeux** : eux seuls sont masqués/refusés pendant une partie.
    #[test]
    fn lanceurs_de_jeux_identifies() {
        assert!(lanceur_de_jeu("GLAUNCHER"));
        assert!(lanceur_de_jeu("EMULATIONSTATION"), "ES-DE lance des jeux");
        assert!(lanceur_de_jeu("STEAM"), "Big Picture lance des jeux");
        assert!(!lanceur_de_jeu("GABLUE TV"));
        assert!(!lanceur_de_jeu("YOUTUBE"));
        assert!(!lanceur_de_jeu("JELLYFIN"));
    }

    /// Un seul frontend vivant : Steam et ES-DE se remplacent. La bibliothèque
    /// n'en ferme aucun (elle épargne Steam : `BASCULER SUR GLAUNCHER` doit y
    /// revenir).
    #[test]
    fn frontends_qui_se_remplacent() {
        assert_eq!(frontend_remplace("STEAM"), Some("EMULATIONSTATION"));
        assert_eq!(frontend_remplace("EMULATIONSTATION"), Some("STEAM"));
        assert_eq!(frontend_remplace("GLAUNCHER"), None);
        assert_eq!(frontend_remplace("YOUTUBE"), None);
    }

    /// Steam est comparé à l'**identique** : `contains("steam")` prendrait un
    /// jeu Steam (`steam_app_<appid>`, `steam_proton`) pour le client —
    /// activation au lieu de lancement, bascule faussée et lignes de frontend
    /// masquées à tort. Les autres applis gardent la sous-chaîne.
    #[test]
    fn steam_reconnu_a_l_identique() {
        assert!(appli_correspond("STEAM", "Steam", ""), "le client, casse comprise");
        assert!(
            appli_correspond("STEAM", "", "com.valvesoftware.Steam"),
            "desktopFileName du flatpak"
        );
        assert!(!appli_correspond("STEAM", "steam_app_570", ""));
        assert!(!appli_correspond("STEAM", "steam_proton", ""));
        assert!(appli_correspond("EMULATIONSTATION", "org.kde.es-de", ""));
    }

    /// La fenêtre active est-elle un lanceur ? Classe et nom `.desktop`
    /// seulement : un titre de jeu ne décide jamais (01/12/2026).
    #[test]
    fn fenetre_active_lanceur() {
        assert!(fenetre_lanceur("glauncher", "glauncher"));
        assert!(fenetre_lanceur("esde", "esde"));
        assert!(fenetre_lanceur("org.kde.es-de", ""));
        assert!(fenetre_lanceur("steam", "steam"), "le client Steam");
        assert!(
            fenetre_lanceur("", "com.valvesoftware.Steam"),
            "desktopFileName du flatpak"
        );
        assert!(!fenetre_lanceur("gwine", "gwine"));
        assert!(!fenetre_lanceur("rocks.shy.VacuumTube", ""));
        // un jeu Steam n'est pas le client : comparaison exacte
        assert!(!fenetre_lanceur("steam_proton", "steam"));
        assert!(!fenetre_lanceur("steam_app_570", ""));
        // ni une fenêtre quelconque : seules la classe et le desktop comptent
        assert!(!fenetre_lanceur("autre", "org.kde.konsole"));
    }

    /// Présence conditionnelle sur l'accueil : bascule seulement avec une app
    /// compagne, `SAUVER REPLAY` seulement avec le buffer, les volumes du jeu
    /// et de l'app seulement avec leur flux. `FERMER` et `PLEIN ECRAN` ne sont
    /// **pas** sur l'accueil (page de la fenêtre active), et les volumes sont
    /// la première chose sous le nom de la fenêtre (demandé le 25/11/2026).
    #[test]
    fn accueil_conditionnel() {
        let bureau = accueil_items(Dispo::default());
        assert_eq!(bureau.get(1), Some(&Entree::Volume), "volumes en tête");
        assert!(!bureau.contains(&Entree::Action("FERMER")));
        assert!(!bureau.contains(&Entree::Action("PLEIN ECRAN")));
        // CONSOLE : aucun en-tête cliquable (il n'ouvrait rien d'utile en jeu),
        // `FERMER` puis `BASCULER` au-dessus des volumes (demandé le
        // 25/11/2026) — et le panneau s'ouvre curseur sur le volume
        let console = accueil_items(Dispo {
            console: true,
            bascule: true,
            ..Dispo::default()
        });
        assert!(!console.contains(&Entree::Fenetre), "en-tête non cliquable");
        assert_eq!(
            console.first(),
            Some(&Entree::Action("FERMER L'APPLICATION")),
            "sans jeu devant : la ligne dit ce qu'elle ferme"
        );
        assert_eq!(console.get(1), Some(&Entree::Basculer));
        assert_eq!(console.get(2), Some(&Entree::Volume));

        // fenêtre active = un jeu publié : la même ligne dit « FERMER LE JEU »
        let console_jeu = accueil_items(Dispo {
            console: true,
            fenetre_jeu: true,
            ..Dispo::default()
        });
        assert_eq!(console_jeu.first(), Some(&Entree::Action("FERMER LE JEU")));

        // partie en cours SANS fenêtre de jeu (sortie lente) : aucune fenêtre
        // à fermer, la ligne force la fin du jeu (demandé le 06/12/2026)
        let console_sans_fenetre = accueil_items(Dispo {
            console: true,
            jeu_publie: true,
            ..Dispo::default()
        });
        assert_eq!(
            console_sans_fenetre.first(),
            Some(&Entree::Action(FORCER_FERMETURE))
        );
        // … y compris quand la fenêtre active est redevenue un lanceur : le
        // jeu tourne toujours, et c'est lui qu'on veut arrêter
        let console_sans_fenetre_lanceur = accueil_items(Dispo {
            console: true,
            jeu_publie: true,
            fenetre_lanceur: true,
            ..Dispo::default()
        });
        assert_eq!(
            console_sans_fenetre_lanceur.first(),
            Some(&Entree::Action(FORCER_FERMETURE))
        );
        // au BUREAU, pas de ligne « forcer » : le menu console est le seul à
        // publier les jeux (le panneau bureau ferme des fenêtres)
        let bureau_sans_fenetre = accueil_items(Dispo {
            jeu_publie: true,
            ..Dispo::default()
        });
        assert!(!bureau_sans_fenetre.contains(&Entree::Action(FORCER_FERMETURE)));
        // geste destructeur : second appui, comme les autres fermetures
        assert!(demande_confirmation(FORCER_FERMETURE));

        // Au BUREAU, aucune ligne `BASCULER` même avec un jeu et une app
        // compagne : le geste vit en mode jeu (console), ou par Home+L2/R2.
        let bureau_bascule = accueil_items(Dispo {
            bascule: true,
            ..Dispo::default()
        });
        assert!(!bureau_bascule.contains(&Entree::Basculer));
        assert_eq!(bureau_bascule.len(), bureau.len());

        // CONSOLE, app compagne SANS jeu : la ligne existe quand même, et son
        // libellé nomme l'application (demandé le 01/12/2026)
        let console_app = accueil_items(Dispo {
            console: true,
            app: true,
            bascule: true,
            ..Dispo::default()
        });
        assert!(console_app.contains(&Entree::Basculer));
        assert_eq!(
            libelle_bascule_pour(false, false, false),
            "BASCULER SUR L'APPLICATION"
        );
        // app devant, sans jeu, glauncher ouvert : la cible est la
        // bibliothèque (signalé le 06/12/2026 — la ligne réactivait l'app)
        assert_eq!(
            libelle_bascule_pour(true, false, true),
            "BASCULER SUR GLAUNCHER"
        );
        // app devant, sans jeu et sans glauncher : la seule cible reste l'app
        assert_eq!(
            libelle_bascule_pour(true, false, false),
            "BASCULER SUR L'APPLICATION"
        );
        // glauncher devant, sans jeu : la cible est l'application
        assert_eq!(
            libelle_bascule_pour(false, false, true),
            "BASCULER SUR L'APPLICATION"
        );
        // même décision pour l'activation : libellé et cible ne divergent pas
        assert!(cible_bascule_sans_jeu(true, true));
        assert!(!cible_bascule_sans_jeu(false, true));
        assert!(!cible_bascule_sans_jeu(true, false));
        // jeu + app, app devant : on retourne au jeu
        assert_eq!(
            libelle_bascule_pour(true, true, true),
            "BASCULER SUR LE JEU"
        );
        // jeu + app, jeu devant : la cible est l'app, la bibliothèque n'y change
        // rien (un jeu minimisé ne fait pas de glauncher la cible)
        assert_eq!(
            libelle_bascule_pour(false, true, true),
            "BASCULER SUR L'APPLICATION"
        );

        // fenêtre active = un LANCEUR de jeux (glauncher, ES-DE) : notre propre
        // bibliothèque, l'accueil console ne propose pas de la fermer
        let console_lanceur = accueil_items(Dispo {
            console: true,
            fenetre_lanceur: true,
            ..Dispo::default()
        });
        assert!(!console_lanceur.iter().any(|e| matches!(
            e,
            Entree::Action("FERMER") | Entree::Action("FERMER LE JEU")
                | Entree::Action("FERMER L'APPLICATION")
        )));
        assert_eq!(console_lanceur.first(), Some(&Entree::Volume));

        assert!(!bureau.contains(&Entree::Action("SAUVER REPLAY")));
        assert!(!bureau.contains(&Entree::VolumeJeu));
        let plein = accueil_items(Dispo {
            replay: true,
            jeu: true,
            app: true,
            ..Dispo::default()
        });
        assert!(plein.contains(&Entree::Action("SAUVER REPLAY")));
        // sauvegarde AVANT l'interrupteur : buffer en marche, c'est elle qu'on
        // vient chercher (l'interrupteur, lui, arrête)
        let i_sauver = plein
            .iter()
            .position(|e| *e == Entree::Action("SAUVER REPLAY"))
            .expect("ligne sauver");
        let i_activer = plein
            .iter()
            .position(|e| *e == Entree::Action("ARRETER LE REPLAY"))
            .expect("ligne interrupteur (libellé d'arrêt quand le buffer tourne)");
        assert!(i_sauver < i_activer, "SAUVER doit précéder l'interrupteur");
        assert!(
            !plein.contains(&Entree::Action("ACTIVER LE REPLAY")),
            "buffer en marche : la ligne ne dit plus ACTIVER"
        );
        assert!(plein.contains(&Entree::VolumeJeu));
        assert!(plein.contains(&Entree::VolumeApp));
        // les trois volumes restent groupés sous l'en-tête
        assert_eq!(
            &plein[1..4],
            &[Entree::Volume, Entree::VolumeJeu, Entree::VolumeApp]
        );
    }

    /// Ouverture du panneau en session console (`GablueGaming`) : le curseur
    /// vise le premier volume, jamais `FERMER` — première ligne de l'accueil
    /// console, donc `selected = 0` suffisait à fermer le jeu sur un appui
    /// réflexe en ouvrant (signalé le 26/11/2026 ; le code testait `--console`,
    /// drapeau du menu système, jamais posé sur le panneau latéral).
    #[test]
    fn ouverture_console_sur_le_volume() {
        let console = accueil_items(Dispo {
            console: true,
            bascule: true,
            ..Dispo::default()
        });
        assert_eq!(
            console.first(),
            Some(&Entree::Action("FERMER L'APPLICATION"))
        );
        let i = curseur_console(true, &console).expect("volume présent en console");
        assert_eq!(console.get(i), Some(&Entree::Volume));
        assert!(i > 0, "le curseur ne tombe jamais sur FERMER");
        // au bureau, c'est la fenêtre active qui décide (boucle), pas ceci
        assert_eq!(curseur_console(false, &console), None);
    }

    /// Les actions de la fenêtre vivent dans SA page, jamais sur l'accueil :
    /// `FERMER` et `PLEIN ECRAN` y sont toujours, et le plein écran disparaît
    /// en session console (tout y est plein écran).
    #[test]
    fn page_fenetre_garde_les_actions() {
        let bureau = fenetre_items(false, false);
        assert_eq!(bureau.first(), Some(&Entree::Action("FERMER")));
        assert!(bureau.contains(&Entree::Action("PLEIN ECRAN")));
        assert!(!bureau.contains(&Entree::Action("RELANCER LE JEU")));
        assert_eq!(bureau.last(), Some(&Entree::Action("CHOISIR FENETRE")));
        let console = fenetre_items(true, false);
        assert!(console.contains(&Entree::Action("FERMER")));
        assert!(!console.contains(&Entree::Action("PLEIN ECRAN")));

        // application .wgp/.lgp active au bureau : RELANCER LE JEU juste sous
        // FERMER, avec la même confirmation armée qu'en mode jeu
        let relancable = fenetre_items(false, true);
        assert_eq!(relancable[0], Entree::Action("FERMER"));
        assert_eq!(relancable[1], Entree::Action("RELANCER LE JEU"));
        assert!(demande_confirmation("RELANCER LE JEU"));
    }

    #[test]
    fn relance_bureau_limitee_aux_paquets_wgp_lgp() {
        assert!(est_paquet_wgp_lgp("/jeux/Celeste.wgp"));
        assert!(est_paquet_wgp_lgp("/jeux/Jeu.lgp"));
        assert!(est_paquet_wgp_lgp("/jeux/Jeu.WGP"));
        assert!(!est_paquet_wgp_lgp("/jeux/Celeste.exe"));
        assert!(!est_paquet_wgp_lgp(""));

        let mut wgp = JeuActif::default();
        wgp.paquet = "/jeux/Celeste.wgp".to_string();
        assert!(jeu_relancable_wgp_lgp(&wgp));
        let mut lgp = JeuActif::default();
        lgp.paquet = "/jeux/Jeu.lgp".to_string();
        assert!(jeu_relancable_wgp_lgp(&lgp));
        let mut steam = JeuActif::default();
        steam.paquet = "/jeux/Jeu.exe".to_string();
        assert!(!jeu_relancable_wgp_lgp(&steam));
        let sans_paquet = JeuActif::default();
        assert!(!jeu_relancable_wgp_lgp(&sans_paquet));
    }

    /// Le menu système (Home maintenu) est le SEUL endroit des sorties depuis
    /// le 25/11/2026 (`SYSTEME` retiré de l'accueil) ; le mode d'à côté dépend
    /// de la session, jamais les deux ; `AFFICHAGE` a absorbé `PERF` (VRR,
    /// HUD, FPS : le même sujet).
    #[test]
    fn categories_et_session() {
        let accueil = accueil_items(Dispo::default());
        assert!(!accueil.iter().any(|e| matches!(e, Entree::SousMenu("SYSTEME", _))));

        let affichage = Cat::Affichage.entrees(Dispo::default());
        for ligne in [
            Entree::Fps,
            Entree::Mango,
            Entree::Action("VRR"),
            Entree::Booster,
            Entree::Style,
        ] {
            assert!(affichage.contains(&ligne), "{ligne:?} doit être dans AFFICHAGE");
        }

        // menu système (Home maintenu) : même règle de sens, et la ligne
        // « déconnecter la manette » seulement si une manette BT est connue
        let menu_bureau = menu_systeme(false, false, false, false);
        assert_eq!(menu_bureau.get(1), Some(&Entree::Action("MODE JEU")));
        assert!(!menu_bureau.contains(&Entree::Action("DECONNECTER LA MANETTE")));
        assert_eq!(menu_bureau.last(), Some(&Entree::Action("ETEINDRE")));
        let menu_console = menu_systeme(true, true, false, false);
        assert_eq!(menu_console.get(1), Some(&Entree::Action("MODE BUREAU")));
        assert!(!menu_console.contains(&Entree::Action("MODE JEU")));
        assert!(menu_console.contains(&Entree::Action("DECONNECTER LA MANETTE")));
        assert!(menu_console.contains(&Entree::Action("TOUT FERMER")));
        // le menu système ne porte NI les manettes Bluetooth/bluetooth ni le
        // réseau (retirés le 30/12/2026) : ce sont des pages de l'accueil
        for absent in [
            Entree::Action("RECHERCHER UNE MANETTE"),
            Entree::Action("MANETTES BLUETOOTH"),
            Entree::Action("OPTIONS RESEAU"),
        ] {
            assert!(!menu_console.contains(&absent), "{absent:?} hors menu système");
            assert!(!menu_bureau.contains(&absent), "{absent:?} hors menu système");
        }
        assert!(accueil.contains(&Entree::Action("MANETTES BLUETOOTH")));
        assert!(accueil.contains(&Entree::Action("OPTIONS AUDIO")));
        assert!(accueil.contains(&Entree::Action("OPTIONS RESEAU")));
        for absent in [
            Entree::Action("OPTIONS AUDIO"),
            Entree::Action("OPTIONS RESEAU"),
        ] {
            assert!(!menu_console.contains(&absent), "{absent:?} hors menu système");
            assert!(!menu_bureau.contains(&absent), "{absent:?} hors menu système");
        }
        // options réseau en dernier sur l'accueil (après l'audio et les
        // catégories)
        assert_eq!(
            accueil.last(),
            Some(&Entree::Action("OPTIONS RESEAU")),
        );
        let i_audio = accueil
            .iter()
            .position(|e| *e == Entree::Action("OPTIONS AUDIO"))
            .expect("options audio");
        let i_reseau = accueil
            .iter()
            .position(|e| *e == Entree::Action("OPTIONS RESEAU"))
            .expect("options réseau");
        assert!(i_audio < i_reseau, "audio avant réseau sur l'accueil");
    }

    /// Icône manette : DualShock 4 / DualSense (USB ou Bluetooth) reconnues,
    /// un micro ou une sortie HDMI ne le sont pas.
    #[test]
    fn audio_detection_manette() {
        assert!(audio_est_manette(&[
            "alsa_input.usb-Sony_Interactive_Entertainment_DualSense_Wireless_Controller-00.Default__Mic__source",
            "DualSense wireless controller (PS5) Internal Microphone",
        ]));
        assert!(audio_est_manette(&["ds4_headphones", "DualShock 4"]));
        assert!(audio_est_manette(&["dualsense_neo_sink", "DualSense (Bluetooth)"]));
        assert!(!audio_est_manette(&[
            "alsa_output.pci-0000_03_00.1.hdmi-stereo",
            "Navi 48 HDMI/DP Audio Controller Stéréo numérique (HDMI) [Sony TV]",
            "Navi 48 HDMI/DP Audio Controller",
        ]));
        assert!(!audio_est_manette(&[
            "alsa_input.usb-Generic_USB_Audio-00.HiFi__Mic__source",
            "USB Audio Microphone",
            "USB Audio",
        ]));
    }

    /// Page OPTIONS AUDIO : sélection, hauteurs et libellés dynamiques.
    #[test]
    fn audio_libelles_et_selection() {
        for e in [
            Entree::AudioSortie(0),
            Entree::AudioEntree(0),
            Entree::AudioAppli(0),
        ] {
            assert!(e.selectionnable(), "{e:?} doit être sélectionnable");
            assert_eq!(e.hauteur(), 66);
        }
        for e in [
            Entree::AudioMessage,
            Entree::AudioAppliTitre,
            Entree::AudioSection("SORTIES"),
            Entree::AudioVide("AUCUNE SORTIE AUDIO"),
        ] {
            assert!(!e.selectionnable(), "{e:?} ne doit pas être sélectionnable");
        }
        assert_eq!(Entree::AudioMessage.hauteur(), 40);
        assert_eq!(Entree::AudioAppliTitre.hauteur(), 84);
        assert_eq!(Entree::AudioSection("SORTIES").hauteur(), 44);
        assert_eq!(Entree::AudioVide("AUCUNE SORTIE AUDIO").hauteur(), 40);
        assert_eq!(joli("OPTIONS AUDIO"), "Options audio");
        assert_eq!(joli("SORTIE APPLICATION"), "Sortie application");
        assert_eq!(joli("ENTREE"), "Entrée");
        assert_eq!(joli("HDMI 1"), "HDMI 1", "sigle HDMI intact");
    }

    /// Page RESEAU : libellés de scan, sélection et hauteurs des lignes.
    #[test]
    fn reseau_libelles_et_selection() {
        assert_eq!(libelle_scan_reseau(false), "SCANNER LES RESEAUX");
        assert_eq!(libelle_scan_reseau(true), "SCAN EN COURS...");
        for e in [Entree::ScanReseau, Entree::Filaire(0), Entree::Wifi(0)] {
            assert!(e.selectionnable(), "{e:?} doit être sélectionnable");
        }
        for e in [Entree::ReseauMessage, Entree::ReseauVide] {
            assert!(!e.selectionnable(), "{e:?} ne doit pas être sélectionnable");
        }
        assert_eq!(Entree::Filaire(0).hauteur(), 66);
        assert_eq!(Entree::Wifi(0).hauteur(), 66);
        assert_eq!(Entree::ReseauMessage.hauteur(), 40);
        assert_eq!(Entree::ReseauVide.hauteur(), 40);
        assert_eq!(texte_dynamique(false, "connecté - 1.2.3.4"), "CONNECTE - 1.2.3.4");
        assert_eq!(texte_dynamique(true, "connecté - 1.2.3.4"), "connecté - 1.2.3.4");
        assert_eq!(joli("RESEAU WIFI"), "Réseau Wi-Fi");
    }

    /// Page MANETTES (TK-22) : libellés de scan, état d'une manette, tri de
    /// l'inventaire et casse MODERNE des textes dynamiques.
    #[test]
    fn manettes_libelles_tri_et_casse() {
        assert_eq!(libelle_scan_manettes(false), "RECHERCHER UNE MANETTE");
        assert_eq!(libelle_scan_manettes(true), "ARRETER LA RECHERCHE");
        let base = gablue_pads::Appareil {
            mac: "AA:BB:CC:DD:EE:01".into(),
            nom: "DualSense Wireless Controller".into(),
            famille: gablue_pads::Famille::Playstation,
            apparie: false,
            connecte: false,
            trusted: false,
            batterie: Some(80),
        };
        assert_eq!(etat_appareil(&base), "NON APPAIREE");
        let appaire = gablue_pads::Appareil {
            apparie: true,
            ..base.clone()
        };
        assert_eq!(etat_appareil(&appaire), "APPAIREE");
        // batterie BlueZ en cache sur une manette débranchée : jamais affichée
        assert_eq!(batterie_visible(&base), None);
        assert_eq!(batterie_visible(&appaire), None);
        let connecte = gablue_pads::Appareil {
            connecte: true,
            ..appaire.clone()
        };
        assert_eq!(etat_appareil(&connecte), "CONNECTEE");
        assert_eq!(batterie_visible(&connecte), Some(80));

        let mut liste = vec![
            gablue_pads::Appareil {
                mac: "AA:BB:CC:DD:EE:03".into(),
                nom: "Xbox Wireless Controller".into(),
                ..base.clone()
            },
            gablue_pads::Appareil {
                mac: "AA:BB:CC:DD:EE:02".into(),
                nom: "8BitDo Pro 2".into(),
                ..appaire.clone()
            },
            gablue_pads::Appareil {
                mac: "AA:BB:CC:DD:EE:04".into(),
                nom: "Manette salon".into(),
                ..connecte
            },
        ];
        trier_appareils(&mut liste);
        let macs: Vec<&str> = liste.iter().map(|a| a.mac.as_str()).collect();
        assert_eq!(
            macs,
            vec!["AA:BB:CC:DD:EE:04", "AA:BB:CC:DD:EE:02", "AA:BB:CC:DD:EE:03"]
        );

        // les textes dynamiques passent par maj_ascii puis joli (MODERNE)
        assert_eq!(maj_ascii("appairée et connectée"), "APPAIREE ET CONNECTEE");
        assert_eq!(maj_ascii("appairage oublié…"), "APPAIRAGE OUBLIE...");
        assert_eq!(joli(&maj_ascii("appairée et connectée")), "Appairée et connectée");
        assert_eq!(joli(&maj_ascii("appairage oublié")), "Appairage oublié");
        assert_eq!(joli(&maj_ascii("non appairée")), "Non appairée");

        // sélection : les lignes de contrôle le sont, les messages non
        for e in [
            Entree::ScanManettes,
            Entree::Manette(0),
            Entree::ManettePrimaire,
            Entree::ManetteOublier,
        ] {
            assert!(e.selectionnable(), "{e:?} doit être sélectionnable");
        }
        for e in [
            Entree::ManettesRecherche,
            Entree::ManettesMessage,
            Entree::ManettesVide,
            Entree::ManetteTitre,
        ] {
            assert!(!e.selectionnable(), "{e:?} ne doit pas être sélectionnable");
        }
        assert_eq!(Entree::Manette(0).hauteur(), 66);
        assert!(joli("ARRETER LA RECHERCHE").starts_with("Arrêter"));
        assert!(joli("OUBLIER L'APPAIRAGE").contains("appairage"));
    }

    /// Scan manuel : le menu système montre l'état, le nombre d'appareils
    /// trouvés et seule l'action ARRETER LE SCAN ; une fois la manette
    /// connectée, l'état reste affiché et plus aucune action ne bloque.
    #[test]
    fn menu_scan_manuel_et_sortie_bloquee() {
        let scan = menu_systeme(true, true, true, false);
        assert_eq!(
            scan,
            vec![
                Entree::ScanEtat,
                Entree::ScanTrouves,
                Entree::Action("ARRETER LE SCAN"),
            ]
        );
        assert!(!Entree::ScanEtat.selectionnable());
        assert!(!Entree::ScanTrouves.selectionnable());
        assert!(Entree::Action("ARRETER LE SCAN").selectionnable());
        let succes = menu_systeme(true, true, false, true);
        assert_eq!(succes, vec![Entree::ScanEtat, Entree::ScanTrouves]);
        assert!(!sortie_menu_autorisee(true, false));
        assert!(sortie_menu_autorisee(false, false));
        assert!(sortie_menu_autorisee(true, true));
    }

    /// Le menu système (`--console`) garde SA liste quand un état est
    /// reconstruit : replay qui tourne, volume relu, etc. `accueil_items` y
    /// posée affichait « Fermer / Volume général / … » à la place des sorties
    /// (vécu le 26/11/2026 en session jeu, buffer de replay actif — le bureau
    /// ne le voyait pas, aucun état n'y déclenche la reconstruction).
    #[test]
    fn menu_systeme_garde_sa_liste() {
        let dispo_console = Dispo {
            replay: true,
            jeu: false,
            app: false,
            bascule: false,
            fenetre_jeu: false,
            jeu_publie: false,
            fenetre_lanceur: false,
            app_active: None,
            app_compagne: None,
            console: true,
        };
        let menu = liste_accueil(true, true, false, false, false, dispo_console);
        assert_eq!(menu.first(), Some(&Entree::Action("MISE EN VEILLE")));
        assert_eq!(menu.last(), Some(&Entree::Action("ETEINDRE")));
        assert!(!menu.contains(&Entree::Volume));
        // le panneau, lui, garde la sienne
        let panneau = liste_accueil(false, true, false, false, false, dispo_console);
        assert_eq!(
            panneau.first(),
            Some(&Entree::Action("FERMER L'APPLICATION"))
        );
        assert!(panneau.contains(&Entree::Volume));
    }

    /// Session console déduite de l'environnement, même règle que
    /// `glauncher::mode` : `GablueGaming` dans le nom de session.
    #[test]
    fn session_console_par_environnement() {
        assert!(est_session_console(Some("GablueGaming"), None));
        assert!(est_session_console(None, Some("GablueGaming:KDE")));
        assert!(est_session_console(None, Some("GablueGaming;KDE")));
        assert!(!est_session_console(Some("KDE"), Some("KDE")));
        assert!(!est_session_console(None, None));
        // un nom qui CONTIENT le nôtre ne compte pas
        assert!(!est_session_console(None, Some("NotGablueGaming")));
    }

    /// Mode jeu : en plus de FERMER LE JEU, RELANCER LE JEU juste dessous ;
    /// une application compagne ouverte derrière la partie (YOUTUBE, GABLUE TV,
    /// JELLYFIN) ajoute sa propre fermeture, au libellé dynamique. Au bureau
    /// aucune de ces lignes.
    #[test]
    fn relancer_et_fermer_appli_en_mode_jeu() {
        let console_jeu = accueil_items(Dispo {
            console: true,
            fenetre_jeu: true,
            ..Dispo::default()
        });
        assert_eq!(console_jeu[0], Entree::Action("FERMER LE JEU"));
        assert_eq!(console_jeu[1], Entree::Action("RELANCER LE JEU"));
        assert!(!console_jeu.contains(&Entree::FermerAppli));
        assert!(demande_confirmation("RELANCER LE JEU"));

        let avec_app = accueil_items(Dispo {
            console: true,
            fenetre_jeu: true,
            app_compagne: Some("YOUTUBE"),
            bascule: true,
            ..Dispo::default()
        });
        let i_relance = avec_app
            .iter()
            .position(|e| *e == Entree::Action("RELANCER LE JEU"))
            .expect("RELANCE presente");
        let i_app = avec_app
            .iter()
            .position(|e| *e == Entree::FermerAppli)
            .expect("FERMER APPLI presente");
        assert!(i_relance < i_app, "fermer l'app vient sous RELANCER");
        assert!(avec_app.contains(&Entree::Basculer));

        // application compagne active + jeu qui tourne : la ligne de fermeture
        // de tête la nomme dynamiquement, sans doublon derrière le jeu
        let app_active = accueil_items(Dispo {
            console: true,
            jeu_publie: true,
            app_active: Some("GABLUE TV"),
            app_compagne: Some("GABLUE TV"),
            bascule: true,
            ..Dispo::default()
        });
        assert_eq!(app_active[0], Entree::Action("FERMER L'APPLICATION"));
        assert!(!app_active.contains(&Entree::FermerAppli));
        assert!(app_active.contains(&Entree::Action("RELANCER LE JEU")));

        // sans jeu : pas de RELANCER
        let sans_jeu = accueil_items(Dispo {
            console: true,
            app_compagne: Some("YOUTUBE"),
            ..Dispo::default()
        });
        assert!(!sans_jeu.contains(&Entree::Action("RELANCER LE JEU")));
        // au bureau : ni RELANCER ni FermerAppli
        let bureau = accueil_items(Dispo {
            fenetre_jeu: true,
            app_compagne: Some("YOUTUBE"),
            ..Dispo::default()
        });
        assert!(!bureau.contains(&Entree::Action("RELANCER LE JEU")));
        assert!(!bureau.contains(&Entree::FermerAppli));

        assert_eq!(
            nom_compagne_fenetre("rocks.shy.VacuumTube", "", ""),
            Some("YOUTUBE")
        );
        assert_eq!(
            nom_compagne_fenetre("gablue-tv", "", "Gablue TV"),
            Some("GABLUE TV")
        );
        assert_eq!(
            nom_compagne_fenetre("org.jellyfin.JellyfinDesktop", "", ""),
            Some("JELLYFIN")
        );
        assert_eq!(nom_compagne_fenetre("org.kde.konsole", "", "Konsole"), None);
    }

    /// RELANCER LE JEU retrouve la commande du jeu : `glauncher --launch
    /// <paquet>` quand le paquet est connu, sinon la cmdline du lanceur
    /// (gwine/lgplaunch avec ses options, ou `gablue-steam-run -- …`).
    #[test]
    fn commande_relance_du_jeu() {
        let pack = bac("relance").join("Celeste.wgp");
        std::fs::write(&pack, "paquet factice").unwrap();
        let jeu = JeuActif {
            slug: "celeste".to_string(),
            nom: "Celeste".to_string(),
            paquet: pack.display().to_string(),
            pids: vec![std::process::id() as i32],
            ..JeuActif::default()
        };
        assert_eq!(
            commande_relance_pour(&jeu, Some("/usr/bin/glauncher")),
            Some(CommandeRelance {
                programme: "/usr/bin/glauncher".to_string(),
                args: vec!["--launch".to_string(), pack.display().to_string()],
            })
        );

        let args = |liste: &[&str]| liste.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            commande_dans_argv(&args(&[
                "/usr/bin/bash",
                "/usr/bin/gwine",
                "--gamescope",
                "--resolution",
                "1080",
                "/jeux/Celeste.wgp",
            ])),
            Some(CommandeRelance {
                programme: "/usr/bin/gwine".to_string(),
                args: args(&[
                    "--gamescope",
                    "--resolution",
                    "1080",
                    "/jeux/Celeste.wgp",
                ]),
            })
        );
        assert_eq!(
            commande_dans_argv(&args(&[
                "/usr/bin/bash",
                "/usr/bin/gablue-steam-run",
                "--nom",
                "Hades II",
                "--",
                "steam",
                "-applaunch",
                "1145350",
            ])),
            Some(CommandeRelance {
                programme: "steam".to_string(),
                args: args(&["-applaunch", "1145350"]),
            })
        );
        assert_eq!(
            commande_dans_argv(&args(&["/usr/bin/lgplaunch", "/jeux/Jeu.lgp"])),
            Some(CommandeRelance {
                programme: "/usr/bin/lgplaunch".to_string(),
                args: args(&["/jeux/Jeu.lgp"]),
            })
        );
    }
}
