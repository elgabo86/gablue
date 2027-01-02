//! Forme du curseur distant (TK-24).
//!
//! KWin publie la forme du curseur courant dans la métadonnée PipeWire
//! `SPA_META_Cursor` (bitmap RGBA prémultiplié + hotspot) du nœud de
//! screencast. KWin n'accepte qu'un seul consommateur utile de ce nœud : un
//! second flux PipeWire (même un simple consommateur de métadonnée) affame le
//! pipeline vidéo après la première image. La forme est donc lue **dans** le
//! pipeline d'encodage existant : `pipewiresrc` demande déjà `SPA_META_Cursor`
//! et le crochet `cursor_hook.c` (LD_PRELOAD dans `gst_helper.py`, voir
//! `media.rs`) intercepte `pw_stream_dequeue_buffer`, lit la métadonnée et
//! écrit chaque changement sur un tube dédié au serveur.
//!
//! Le format échangé sur la WebSocket est dédupliqué par empreinte du bitmap,
//! de la taille et du hotspot (`id`) ; le bitmap voyage en RGBA **droit**
//! (non prémultiplié) encodé en base64. KWin met `spa_meta_cursor.id = 1`
//! constant : ne jamais dédupliquer sur cet id ; `id = 0` = curseur invisible
//! (publié comme `{t:"cursor",hidden:true}`).

use std::sync::Mutex;

use base64::Engine;
use serde_json::{json, Value};

pub const MAX_CURSOR_DIMENSION: usize = 384;

/// Forme de curseur prête pour le client ou la page web.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorShape {
    /// Empreinte FNV-1a du bitmap, de la taille et du hotspot (0 = caché).
    pub id: u64,
    /// Curseur distant invisible (`spa_meta_cursor.id == 0`).
    pub hidden: bool,
    pub width: u32,
    pub height: u32,
    pub hotx: i32,
    pub hoty: i32,
    /// RGBA droit (non prémultiplié), `width * height * 4` octets.
    pub rgba: Vec<u8>,
}

impl CursorShape {
    pub fn hidden() -> Self {
        Self {
            id: 0,
            hidden: true,
            width: 0,
            height: 0,
            hotx: 0,
            hoty: 0,
            rgba: Vec::new(),
        }
    }

    /// Construit une forme depuis une bitmap RGBA prémultipliée (format KWin
    /// `QImage::Format_RGBA8888_Premultiplied`). Rejette les dimensions hors
    /// bornes ou une bitmap de taille incohérente.
    pub fn from_premultiplied(
        width: u32,
        height: u32,
        hotx: i32,
        hoty: i32,
        src: &[u8],
    ) -> Option<Self> {
        let w = width as usize;
        let h = height as usize;
        if w == 0 || h == 0 || w > MAX_CURSOR_DIMENSION || h > MAX_CURSOR_DIMENSION {
            return None;
        }
        if src.len() < w * h * 4 {
            return None;
        }
        let mut rgba = src[..w * h * 4].to_vec();
        unpremultiply_rgba(&mut rgba);
        let hotx = hotx.clamp(0, width.saturating_sub(1) as i32);
        let hoty = hoty.clamp(0, height.saturating_sub(1) as i32);
        let id = shape_id(&rgba, width, height, hotx, hoty);
        Some(CursorShape {
            id,
            hidden: false,
            width,
            height,
            hotx,
            hoty,
            rgba,
        })
    }

    /// Décode une ligne du crochet LD_PRELOAD (`cursor_hook.c`) : bitmap RGBA
    /// **prémultipliée** en base64, ou `{"hidden":true}`.
    pub fn from_hook_json(line: &str) -> Option<Self> {
        let msg: Value = serde_json::from_str(line).ok()?;
        if msg.get("hidden").and_then(|v| v.as_bool()) == Some(true) {
            return Some(Self::hidden());
        }
        let width = msg.get("width")?.as_u64()? as u32;
        let height = msg.get("height")?.as_u64()? as u32;
        let hotx = msg.get("hotx").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let hoty = msg.get("hoty").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let raw = msg.get("rgba")?.as_str()?;
        let premul = base64::engine::general_purpose::STANDARD
            .decode(raw)
            .ok()?;
        Self::from_premultiplied(width, height, hotx, hoty, &premul)
    }

    pub fn id_hex(&self) -> String {
        if self.hidden {
            "hidden".to_string()
        } else {
            format!("{:016x}", self.id)
        }
    }

    pub fn to_json(&self) -> Value {
        if self.hidden {
            return json!({"t": "cursor", "hidden": true});
        }
        json!({
            "t": "cursor",
            "id": self.id_hex(),
            "width": self.width,
            "height": self.height,
            "hotx": self.hotx,
            "hoty": self.hoty,
            "rgba": base64::engine::general_purpose::STANDARD.encode(&self.rgba),
        })
    }

    pub fn to_ws_json(&self) -> String {
        self.to_json().to_string()
    }

    /// Décode le message `{t:"cursor", ...}` (côté client natif ou page web).
    /// `None` si le message n'est pas un curseur ou est malformé.
    pub fn from_json(msg: &Value) -> Option<Self> {
        let typ = msg
            .get("t")
            .and_then(|v| v.as_str())
            .or_else(|| msg.get("type").and_then(|v| v.as_str()))
            .unwrap_or("");
        if typ != "cursor" {
            return None;
        }
        if msg.get("hidden").and_then(|v| v.as_bool()) == Some(true) {
            return Some(Self::hidden());
        }
        let width = msg.get("width")?.as_u64()?;
        let height = msg.get("height")?.as_u64()?;
        if width == 0
            || height == 0
            || width as usize > MAX_CURSOR_DIMENSION
            || height as usize > MAX_CURSOR_DIMENSION
        {
            return None;
        }
        let hotx = msg.get("hotx").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let hoty = msg.get("hoty").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let raw = msg.get("rgba")?.as_str()?;
        let rgba = base64::engine::general_purpose::STANDARD
            .decode(raw)
            .ok()?;
        let w = width as usize;
        let h = height as usize;
        if rgba.len() != w * h * 4 {
            return None;
        }
        let hotx = hotx.clamp(0, width.saturating_sub(1) as i32);
        let hoty = hoty.clamp(0, height.saturating_sub(1) as i32);
        let id = msg
            .get("id")
            .and_then(|v| v.as_str())
            .and_then(|s| u64::from_str_radix(s, 16).ok())
            .unwrap_or_else(|| shape_id(&rgba, width as u32, height as u32, hotx, hoty));
        Some(CursorShape {
            id,
            hidden: false,
            width: width as u32,
            height: height as u32,
            hotx,
            hoty,
            rgba,
        })
    }
}

pub fn parse_ws_message(msg: &Value) -> Option<CursorShape> {
    CursorShape::from_json(msg)
}

/// RGBA prémultiplié → RGBA droit (les canaux ne dépassent jamais l'alpha).
pub fn unpremultiply_rgba(px: &mut [u8]) {
    for p in px.chunks_exact_mut(4) {
        let a = p[3];
        if a == 0 {
            p[0] = 0;
            p[1] = 0;
            p[2] = 0;
        } else if a < 255 {
            let a = a as u32;
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

/// Empreinte de forme : pixels + géométrie + hotspot (FNV-1a 64 bits).
pub fn shape_id(rgba: &[u8], width: u32, height: u32, hotx: i32, hoty: i32) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET;
    for b in rgba {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(PRIME);
    }
    for v in [width, height, hotx as u32, hoty as u32] {
        hash ^= v as u64;
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Déduplication côté producteur : un même `id` n'est émis qu'une fois.
#[derive(Default)]
pub struct CursorTracker {
    last_id: Option<u64>,
    current_json: Option<String>,
}

impl CursorTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.last_id = None;
        self.current_json = None;
    }

    /// Renvoie la forme quand elle change (nouvelle empreinte), sinon `None`.
    pub fn update(&mut self, shape: CursorShape) -> Option<CursorShape> {
        if self.last_id == Some(shape.id) {
            return None;
        }
        self.last_id = Some(shape.id);
        self.current_json = Some(shape.to_ws_json());
        Some(shape)
    }

    pub fn current_json(&self) -> Option<&str> {
        self.current_json.as_deref()
    }
}

/// État partagé serveur → sessions WS : forme courante (envoyée à une
/// nouvelle connexion) et diffusion aux sessions existantes. La déduplication
/// vit ici : plusieurs encodeurs (un par spectateur) peuvent lire le même
/// curseur KWin.
pub struct CursorShared {
    pub current_json: Mutex<Option<String>>,
    pub tx: tokio::sync::broadcast::Sender<String>,
    tracker: Mutex<CursorTracker>,
}

impl CursorShared {
    pub fn new() -> Self {
        let (tx, _) = tokio::sync::broadcast::channel(8);
        Self {
            current_json: Mutex::new(None),
            tx,
            tracker: Mutex::new(CursorTracker::new()),
        }
    }

    pub fn reset(&self) {
        if let Ok(mut cur) = self.current_json.lock() {
            *cur = None;
        }
        if let Ok(mut t) = self.tracker.lock() {
            t.reset();
        }
    }

    pub fn publish(&self, shape: CursorShape) {
        let changed = {
            let mut t = match self.tracker.lock() {
                Ok(t) => t,
                Err(_) => return,
            };
            t.update(shape).is_some()
        };
        if !changed {
            return;
        }
        let text = {
            let t = match self.tracker.lock() {
                Ok(t) => t,
                Err(_) => return,
            };
            t.current_json().map(|s| s.to_string())
        };
        let Some(text) = text else { return };
        gshine_core::util::log(
            "CURSEUR",
            if text.contains("\"hidden\":true") {
                "curseur distant masqué"
            } else {
                "forme du curseur distant mise à jour"
            },
        );
        if let Ok(mut cur) = self.current_json.lock() {
            *cur = Some(text.clone());
        }
        let _ = self.tx.send(text);
    }
}

impl Default for CursorShared {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn premul(r: u8, g: u8, b: u8, a: u8) -> [u8; 4] {
        let a32 = a as u32;
        [
            ((r as u32 * a32 + 127) / 255) as u8,
            ((g as u32 * a32 + 127) / 255) as u8,
            ((b as u32 * a32 + 127) / 255) as u8,
            a,
        ]
    }

    #[test]
    fn decode_premultiplied_bitmap_to_straight_rgba() {
        let px = premul(200, 100, 50, 128);
        let shape = CursorShape::from_premultiplied(1, 1, 0, 0, &px).unwrap();
        assert!(!shape.hidden);
        assert_eq!((shape.width, shape.height), (1, 1));
        // Retour aux valeurs droites à ±1 près (arrondi).
        assert!((shape.rgba[0] as i32 - 200).abs() <= 1);
        assert!((shape.rgba[1] as i32 - 100).abs() <= 1);
        assert!((shape.rgba[2] as i32 - 50).abs() <= 1);
        assert_eq!(shape.rgba[3], 128);
        assert!(CursorShape::from_premultiplied(0, 1, 0, 0, &px).is_none());
        assert!(CursorShape::from_premultiplied(1, 1, 0, 0, &[1, 2, 3]).is_none());
    }

    #[test]
    fn hook_json_premultiplied_et_cache() {
        let px = premul(200, 100, 50, 128);
        let raw = base64::engine::general_purpose::STANDARD.encode(px);
        let line = format!(
            "{{\"width\":1,\"height\":1,\"hotx\":0,\"hoty\":0,\"rgba\":\"{}\"}}",
            raw
        );
        let shape = CursorShape::from_hook_json(&line).unwrap();
        assert_eq!((shape.width, shape.height), (1, 1));
        assert!((shape.rgba[0] as i32 - 200).abs() <= 1);
        assert_eq!(
            CursorShape::from_hook_json("{\"hidden\":true}").unwrap(),
            CursorShape::hidden()
        );
        assert!(CursorShape::from_hook_json("{\"width\":0}").is_none());
    }

    #[test]
    fn shape_id_stable_and_sensitive() {
        let px = vec![10u8, 20, 30, 40, 50, 60, 70, 80];
        let a = shape_id(&px, 2, 1, 0, 0);
        assert_eq!(a, shape_id(&px, 2, 1, 0, 0));
        assert_ne!(a, shape_id(&px, 1, 2, 0, 0));
        assert_ne!(a, shape_id(&px, 2, 1, 3, 3));
        let mut px2 = px.clone();
        px2[0] = 11;
        assert_ne!(a, shape_id(&px2, 2, 1, 0, 0));
    }

    #[test]
    fn tracker_dedup_shape_change_et_cache() {
        let a = CursorShape::from_premultiplied(2, 1, 0, 0, &[255, 0, 0, 255, 0, 255, 0, 255])
            .unwrap();
        let mut t = CursorTracker::new();
        assert!(t.update(a.clone()).is_some());
        assert!(t.current_json().unwrap().contains("\"t\":\"cursor\""));
        // Même forme répétée (même que KWin renvoie à chaque frame) : rien.
        assert!(t.update(a.clone()).is_none());
        // Même bitmap, hotspot différent : changement de forme.
        let mut b = a.clone();
        b.hotx = 1;
        b.id = shape_id(&b.rgba, b.width, b.height, b.hotx, b.hoty);
        assert!(t.update(b).is_some());
        // Pixel différent : changement de forme.
        let c = CursorShape::from_premultiplied(2, 1, 0, 0, &[0, 0, 255, 255, 0, 255, 0, 255])
            .unwrap();
        assert!(t.update(c).is_some());
        // Caché puis visible : caché dédupliqué, puis forme ré-émise.
        assert!(t.update(CursorShape::hidden()).is_some());
        assert!(t.current_json().unwrap().contains("\"hidden\":true"));
        assert!(t.update(CursorShape::hidden()).is_none());
        assert!(t.update(a).is_some());
    }

    #[test]
    fn ws_json_roundtrip_validation_et_hidden() {
        let shape = CursorShape::from_premultiplied(
            2,
            2,
            1,
            1,
            &[
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
            ],
        )
        .unwrap();
        let msg = shape.to_json();
        let back = parse_ws_message(&msg).unwrap();
        assert_eq!(back.width, 2);
        assert_eq!(back.height, 2);
        assert_eq!((back.hotx, back.hoty), (1, 1));
        assert_eq!(back.rgba, shape.rgba);
        assert_eq!(back.id, shape.id);

        let hidden = parse_ws_message(&CursorShape::hidden().to_json()).unwrap();
        assert!(hidden.hidden);
        assert_eq!(hidden.id, 0);

        let mut bad = msg.clone();
        bad["rgba"] = json!("not-base64");
        assert!(parse_ws_message(&bad).is_none());
        let mut wrong = msg;
        wrong["width"] = json!(3);
        assert!(parse_ws_message(&wrong).is_none());
        assert!(parse_ws_message(&json!({"t": "clipboard", "text": "x"})).is_none());
    }
}
