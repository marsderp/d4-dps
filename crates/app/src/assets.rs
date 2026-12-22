//! Default glyph templates and activity markers shipped with the app.
//! They are copied into the config folder on first run, and refreshed after
//! an update unless the user replaced them (calibration or "Teach").

use std::path::Path;

macro_rules! files {
    ($dir:literal: $($f:literal),* $(,)?) => {
        &[$(($f, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/", $dir, "/", $f)) as &[u8])),*]
    };
}

const MARKERS: &[(&str, &[u8])] = files!("markers": "Dungeon_cleared.json", "Dungeon_cleared.png", "Echoing_Hatred.json", "Echoing_Hatred.png", "Helltide.json", "Helltide.png", "HUD.json", "HUD.png", "Inventory.json", "Inventory.png", "Life_globe.json", "Life_globe.png", "Nightmare_Dungeon.json", "Nightmare_Dungeon.png", "Pit.json", "Pit.png", "Pit_Depth.json", "Pit_Depth.png", "Slay_the_Boss.json", "Slay_the_Boss.png", "Tier.json", "Tier.png", "Tower.json", "Tower.png", "Tower_Floor.json", "Tower_Floor.png", "Training_Grounds.json", "Training_Grounds.png", "You_have_died.json", "You_have_died.png");
const TEMPLATES: &[(&str, &[u8])] = files!("templates": "0.png", "0@1.png", "0@2.png", "1.png", "1@1.png", "1@2.png", "1@3.png", "1@4.png", "2.png", "2@1.png", "2@2.png", "2@3.png", "3.png", "4.png", "4@1.png", "4@2.png", "5.png", "6.png", "6@1.png", "6@2.png", "7.png", "7@1.png", "8.png", "8@1.png", "8@2.png", "9.png", "9@1.png", "9@2.png", "B.png", "B@1.png", "B@2.png", "B@3.png", "K.png", "M.png", "T.png", "T@1.png", "k_lower.png");

/// Copy bundled files into `config_dir`. A bundled file is (re)written when
/// it is missing, or when it still matches what an older version shipped
/// (tracked in `.bundled`), so user-made files are never overwritten.
pub fn install(config_dir: &Path) {
    let stamp = config_dir.join(".bundled");
    let old: std::collections::HashMap<String, u64> = std::fs::read_to_string(&stamp)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let mut new = std::collections::HashMap::new();
    for (sub, files) in [("activities", MARKERS), ("templates", TEMPLATES)] {
        let dir = config_dir.join(sub);
        let _ = std::fs::create_dir_all(&dir);
        for (name, bytes) in files {
            let key = format!("{sub}/{name}");
            let path = dir.join(name);
            let want = hash(bytes);
            let write = match std::fs::read(&path) {
                Err(_) => true,
                Ok(cur) => {
                    let h = hash(&cur);
                    h != want && old.get(&key) == Some(&h)
                }
            };
            if write {
                let _ = std::fs::write(&path, bytes);
            }
            new.insert(key, want);
        }
    }
    if let Ok(s) = serde_json::to_string(&new) {
        let _ = std::fs::write(stamp, s);
    }
}

/// FNV-1a, enough to tell file versions apart.
fn hash(b: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
