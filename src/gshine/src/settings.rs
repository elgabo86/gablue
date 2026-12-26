use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;

use crate::util::parse_size;

pub const DEFAULT_FPS: u32 = 60;
pub const DEFAULT_SIZE: &str = "1920x1080";
pub const DEFAULT_MAX_SIZE: &str = "1920x1080";
pub const DEFAULT_QUALITY: &str = "auto";
#[allow(dead_code)]
pub const FALLBACK_FIXED_QUALITY: &str = "medium";
pub const AUTO_FLOOR_BITRATE: u32 = 400_000;
// Plafond Auto : 12 Mbit/s (débit du cran Haute fixe, même échelle 1,0 que
// Très haute). Viser 16 Mbit/s sur un tunnel ~12 Mbit/s saturait le lien et
// provoquait une image clé IDR de ~200 Ko (gel ~200 ms) puis une baisse de
// pression à ~10 Mbit/s (Très haute → Haute). Le cran fixe Très haute à
// 16 Mbit/s reste disponible à la main.
pub const AUTO_MAX_BITRATE: u32 = 12_000_000;
pub const AUTO_START_BITRATE: u32 = 2_500_000;
pub const AUTO_MEDIUM_THRESHOLD: f64 = 1_400_000.0;
pub const AUTO_HIGH_THRESHOLD: f64 = 6_000_000.0;
pub const AUTO_VERYHIGH_THRESHOLD: f64 = 12_000_000.0;

pub const QUALITY_LOW_BITRATE: u32 = 800_000;
pub const QUALITY_MEDIUM_BITRATE: u32 = 2_500_000;
pub const QUALITY_HIGH_BITRATE: u32 = 12_000_000;
pub const QUALITY_VERYHIGH_BITRATE: u32 = 16_000_000;
pub const QUALITY_LOW_SCALE: f64 = 0.5;
pub const QUALITY_MEDIUM_SCALE: f64 = 0.75;
pub const QUALITY_HIGH_SCALE: f64 = 1.0;
pub const QUALITY_VERYHIGH_SCALE: f64 = 1.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    pub fps: u32,
    pub size: String,
    pub max_size: String,
    pub quality: String,
    pub mangohud: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            fps: DEFAULT_FPS,
            size: DEFAULT_SIZE.to_string(),
            max_size: DEFAULT_MAX_SIZE.to_string(),
            quality: DEFAULT_QUALITY.to_string(),
            mangohud: false,
        }
    }
}

pub fn quality_scale(mode: &str) -> f64 {
    match mode {
        "low" => QUALITY_LOW_SCALE,
        "medium" => QUALITY_MEDIUM_SCALE,
        "high" => QUALITY_HIGH_SCALE,
        "veryhigh" => QUALITY_VERYHIGH_SCALE,
        _ => QUALITY_MEDIUM_SCALE,
    }
}

pub fn quality_bitrate(mode: &str) -> u32 {
    match mode {
        "low" => QUALITY_LOW_BITRATE,
        "medium" => QUALITY_MEDIUM_BITRATE,
        "high" => QUALITY_HIGH_BITRATE,
        "veryhigh" => QUALITY_VERYHIGH_BITRATE,
        _ => QUALITY_MEDIUM_BITRATE,
    }
}

pub fn auto_quality_for_bitrate(bitrate: f64) -> &'static str {
    if bitrate >= AUTO_VERYHIGH_THRESHOLD {
        "veryhigh"
    } else if bitrate >= AUTO_HIGH_THRESHOLD {
        "high"
    } else if bitrate >= AUTO_MEDIUM_THRESHOLD {
        "medium"
    } else {
        "low"
    }
}

#[allow(dead_code)]
pub fn encode_size(width: u32, height: u32, quality: &str) -> (u32, u32) {
    let scale = quality_scale(quality);
    let w = (((width as f64 * scale) as u32) / 2 * 2).max(2);
    let h = (((height as f64 * scale) as u32) / 2 * 2).max(2);
    (w, h)
}

pub fn scaled_dims(width: u32, height: u32, scale: f64) -> (u32, u32) {
    let w = (((width as f64 * scale) as u32) / 2 * 2).max(2);
    let h = (((height as f64 * scale) as u32) / 2 * 2).max(2);
    (w, h)
}

fn clean_size(raw: &Value, field_err: &str) -> Result<String, String> {
    let s = match raw {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return Err(field_err.to_string()),
    };
    let (w, h) = parse_size(&s).map_err(|_| field_err.to_string())?;
    if w < 16 || h < 16 || w > 7680 || h > 4320 {
        return Err("résolution invalide (16..7680 x 16..4320)".to_string());
    }
    Ok(format!("{}x{}", w, h))
}

impl Settings {
    pub fn normalize_with(&self, raw: Option<&Value>) -> Result<Settings, String> {
        let obj = match raw {
            Some(Value::Object(m)) => Some(m),
            _ => None,
        };
        let get = |k: &str| -> Option<&Value> { obj.and_then(|m| m.get(k)) };
        let fps_val = get("fps");
        let fps = match fps_val {
            None => self.fps,
            Some(Value::Bool(_)) => return Err("fps invalide (entier 1..144 attendu)".to_string()),
            Some(Value::Number(n)) => {
                let f = n
                    .as_i64()
                    .ok_or_else(|| "fps invalide (entier 1..144 attendu)".to_string())?;
                if !(1..=144).contains(&f) {
                    return Err("fps invalide (entier 1..144 attendu)".to_string());
                }
                f as u32
            }
            Some(Value::String(s)) => {
                let f: i64 = s
                    .parse()
                    .map_err(|_| "fps invalide (entier 1..144 attendu)".to_string())?;
                if !(1..=144).contains(&f) {
                    return Err("fps invalide (entier 1..144 attendu)".to_string());
                }
                f as u32
            }
            _ => return Err("fps invalide (entier 1..144 attendu)".to_string()),
        };
        let size = match get("size") {
            None => self.size.clone(),
            Some(v) => clean_size(v, "résolution invalide (format WxH attendu)")?,
        };
        let max_size = match get("max_size") {
            None => self.max_size.clone(),
            Some(v) => {
                let s = clean_size(v, "résolution max invalide (format WxH attendu)")?;
                let (w, h) = parse_size(&s).unwrap();
                if w < 16 || h < 16 || w > 7680 || h > 4320 {
                    return Err("résolution max invalide (16..7680 x 16..4320)".to_string());
                }
                s
            }
        };
        let quality = match get("quality") {
            None => self.quality.clone(),
            Some(Value::String(s)) => {
                if !matches!(s.as_str(), "low" | "medium" | "high" | "veryhigh" | "auto") {
                    return Err(
                        "qualité invalide (low, medium, high, veryhigh ou auto attendu)".to_string()
                    );
                }
                s.clone()
            }
            Some(_) => {
                return Err(
                    "qualité invalide (low, medium, high, veryhigh ou auto attendu)".to_string(),
                )
            }
        };
        let mangohud = match get("mangohud") {
            None => self.mangohud,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err("mangohud invalide (booléen attendu)".to_string()),
        };
        Ok(Settings {
            fps,
            size,
            max_size,
            quality,
            mangohud,
        })
    }

    pub fn normalize(&self, raw: &Value) -> Result<Settings, String> {
        self.normalize_with(Some(raw))
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    pub fn patch_keys(msg: &Value) -> Value {
        let mut out = serde_json::Map::new();
        if let Some(obj) = msg.as_object() {
            for k in ["fps", "size", "max_size", "quality", "mangohud"] {
                if let Some(v) = obj.get(k) {
                    out.insert(k.to_string(), v.clone());
                }
            }
        }
        Value::Object(out)
    }

    pub fn load_file(path: &Path, defaults: &Settings) -> Option<Settings> {
        let text = fs::read_to_string(path).ok()?;
        let val: Value = serde_json::from_str(&text).ok()?;
        defaults.normalize(&val).ok()
    }

    pub fn save_file(path: &Path, settings: &Settings) -> bool {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = path.with_file_name(format!(
            "{}.tmp",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("settings.json")
        ));
        match serde_json::to_string_pretty(settings) {
            Ok(mut text) => {
                text.push('\n');
                if fs::write(&tmp, text).is_ok() {
                    return fs::rename(&tmp, path).is_ok();
                }
            }
            Err(_) => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn presets_qualite_et_echelle() {
        assert_eq!(DEFAULT_QUALITY, "auto");
        assert_eq!(FALLBACK_FIXED_QUALITY, "medium");
        let scales = [
            quality_scale("low"),
            quality_scale("medium"),
            quality_scale("high"),
            quality_scale("veryhigh"),
        ];
        let bitrates = [
            quality_bitrate("low"),
            quality_bitrate("medium"),
            quality_bitrate("high"),
            quality_bitrate("veryhigh"),
        ];
        assert_eq!(scales, [0.5, 0.75, 1.0, 1.0]);
        assert_eq!(bitrates, [800_000, 2_500_000, 12_000_000, 16_000_000]);
        assert_eq!(encode_size(1280, 720, "high"), (1280, 720));
        assert_eq!(encode_size(1280, 720, "medium"), (960, 540));
        assert_eq!(encode_size(1280, 720, "low"), (640, 360));
        assert_eq!(encode_size(854, 480, "high"), (854, 480));
        assert_eq!(encode_size(854, 480, "medium"), (640, 360));
        assert_eq!(auto_quality_for_bitrate(400_000.0), "low");
        assert_eq!(auto_quality_for_bitrate(1_400_000.0), "medium");
        assert_eq!(auto_quality_for_bitrate(6_000_000.0), "high");
        assert_eq!(auto_quality_for_bitrate(12_000_000.0), "veryhigh");
    }

    #[test]
    fn defauts_et_normalisation() {
        let base = Settings::default();
        assert_eq!(base.fps, 60);
        assert_eq!(base.size, "1920x1080");
        assert_eq!(base.max_size, "1920x1080");
        assert_eq!(base.quality, "auto");
        assert!(!base.mangohud);
        let mk = |v: Value| base.normalize(&v).unwrap();
        assert_eq!(
            mk(json!({"fps": 60, "size": "1920x1080", "quality": "low"})),
            Settings {
                fps: 60,
                size: "1920x1080".into(),
                max_size: "1920x1080".into(),
                quality: "low".into(),
                mangohud: false
            }
        );
        assert_eq!(
            mk(json!({"fps": "30", "size": "854X480", "quality": "medium"})).size,
            "854x480"
        );
        assert_eq!(
            mk(json!({"fps": 60, "size": "1920x1080", "max_size": "1280X720", "quality": "high", "mangohud": true})),
            Settings {
                fps: 60,
                size: "1920x1080".into(),
                max_size: "1280x720".into(),
                quality: "high".into(),
                mangohud: true
            }
        );
        assert_eq!(mk(json!({"max_size": "2560x1440"})).max_size, "2560x1440");
        assert_eq!(mk(json!({"quality": "veryhigh"})).quality, "veryhigh");
    }

    #[test]
    fn valeurs_invalides_refusees() {
        let base = Settings::default();
        for bad in [
            json!({"fps": 0}),
            json!({"fps": 200}),
            json!({"fps": "abc"}),
            json!({"fps": true}),
            json!({"size": "abc"}),
            json!({"size": "0x720"}),
            json!({"size": "9000x9000"}),
            json!({"max_size": "abc"}),
            json!({"max_size": "0x720"}),
            json!({"max_size": "9000x9000"}),
            json!({"quality": "ultra"}),
            json!({"mangohud": "yes"}),
            json!({"mangohud": 1}),
        ] {
            assert!(base.normalize(&bad).is_err(), "devrait refuser {}", bad);
        }
    }

    #[test]
    fn patch_keys_et_fichier() {
        let msg = json!({"t": "settings", "quality": "high", "fps": 30, "inconnu": 1});
        let patch = Settings::patch_keys(&msg);
        assert_eq!(patch, json!({"fps": 30, "quality": "high"}));
        let dir = std::env::temp_dir().join(format!("gshine-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("client-settings.json");
        let s = Settings { fps: 30, size: "960x540".into(), max_size: "1280x720".into(), quality: "low".into(), mangohud: true };
        assert!(Settings::save_file(&file, &s));
        let loaded = Settings::load_file(&file, &Settings::default()).unwrap();
        assert_eq!(loaded, s);
        assert!(Settings::load_file(&dir.join("absent.json"), &Settings::default()).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
