//! Copies the offline OpenSeadragon viewer template and metadata into a capture folder.

use std::fmt::Write as _;

use mapstitch_core::{Result, TileStore, ZoomLevel};

const INDEX_HTML: &str = include_str!("../../../viewer/index.html");
const VIEWER_JS: &str = include_str!("../../../viewer/viewer.js");
const OPENSEADRAGON_JS: &[u8] = include_bytes!("../../../viewer/openseadragon.min.js");
const OPENSEADRAGON_LICENSE: &str = include_str!("../../../viewer/LICENSE-openseadragon.txt");

/// One pyramid layer exposed in `viewer.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewerLayer {
    pub level: ZoomLevel,
    pub tiles_url: String,
    pub format: String,
    pub tile_size: u32,
    pub overlap: u32,
    pub width: u32,
    pub height: u32,
}

/// Metadata written to `viewer.json` and `viewer-config.js` in a capture folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewerConfig {
    pub date: String,
    pub tile_count: u32,
    pub layers: Vec<ViewerLayer>,
}

/// Copies `index.html`, `viewer.js`, `openseadragon.min.js`, `LICENSE-openseadragon.txt`,
/// `viewer.json`, and `viewer-config.js` into `store`.
pub fn install_viewer(store: &mut dyn TileStore, config: &ViewerConfig) -> Result<()> {
    store.write_file("index.html", INDEX_HTML.as_bytes())?;
    store.write_file("viewer.js", VIEWER_JS.as_bytes())?;
    store.write_file("openseadragon.min.js", OPENSEADRAGON_JS)?;
    store.write_file(
        "LICENSE-openseadragon.txt",
        OPENSEADRAGON_LICENSE.as_bytes(),
    )?;

    let json = format_viewer_json(config);
    store.write_file("viewer.json", json.as_bytes())?;

    let js = format!("window.VIEWER_CONFIG = {json};\n");
    store.write_file("viewer-config.js", js.as_bytes())?;
    Ok(())
}

fn format_viewer_json(config: &ViewerConfig) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "  \"date\": \"{}\",", escape_json(&config.date));
    let _ = writeln!(out, "  \"tileCount\": {},", config.tile_count);
    let _ = writeln!(out, "  \"layers\": [");
    for (idx, layer) in config.layers.iter().enumerate() {
        let level_str = match layer.level {
            ZoomLevel::L1 => "L1",
            ZoomLevel::L2 => "L2",
        };
        let comma = if idx + 1 < config.layers.len() {
            ","
        } else {
            ""
        };
        let _ = writeln!(out, "    {{");
        let _ = writeln!(out, "      \"level\": \"{level_str}\",");
        let _ = writeln!(
            out,
            "      \"tilesUrl\": \"{}\",",
            escape_json(&layer.tiles_url)
        );
        let _ = writeln!(out, "      \"format\": \"{}\",", escape_json(&layer.format));
        let _ = writeln!(out, "      \"tileSize\": {},", layer.tile_size);
        let _ = writeln!(out, "      \"overlap\": {},", layer.overlap);
        let _ = writeln!(out, "      \"width\": {},", layer.width);
        let _ = writeln!(out, "      \"height\": {}", layer.height);
        let _ = writeln!(out, "    }}{comma}");
    }
    let _ = writeln!(out, "  ]");
    let _ = write!(out, "}}");
    out
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mapstitch_core::{Error, Frame, TileId};
    use std::collections::HashMap;

    struct FakeStore(HashMap<String, Vec<u8>>);

    impl TileStore for FakeStore {
        fn write_tile(&mut self, _: TileId, _: &Frame) -> Result<()> {
            Ok(())
        }
        fn read_tile(&self, _: TileId) -> Result<Frame> {
            Err(Error::Port("unused".into()))
        }
        fn write_pyramid_tile(&mut self, _: u32, _: u32, _: u32, _: &Frame) -> Result<()> {
            Ok(())
        }
        fn write_file(&mut self, relative_path: &str, bytes: &[u8]) -> Result<()> {
            self.0.insert(relative_path.to_string(), bytes.to_vec());
            Ok(())
        }
    }

    #[test]
    fn installs_offline_viewer_files_and_two_layer_config() {
        let mut store = FakeStore(HashMap::new());
        let cfg = ViewerConfig {
            date: "20261204-120000".into(),
            tile_count: 48,
            layers: vec![
                ViewerLayer {
                    level: ZoomLevel::L1,
                    tiles_url: "map_files/".into(),
                    format: "jpg".into(),
                    tile_size: 256,
                    overlap: 0,
                    width: 2048,
                    height: 1536,
                },
                ViewerLayer {
                    level: ZoomLevel::L2,
                    tiles_url: "l2/map_files/".into(),
                    format: "jpg".into(),
                    tile_size: 256,
                    overlap: 0,
                    width: 6000,
                    height: 4000,
                },
            ],
        };

        install_viewer(&mut store, &cfg).expect("install viewer");

        for file in [
            "index.html",
            "viewer.js",
            "openseadragon.min.js",
            "LICENSE-openseadragon.txt",
            "viewer.json",
            "viewer-config.js",
        ] {
            let bytes = store.0.get(file).expect(file);
            assert!(!bytes.is_empty(), "{file} must not be empty");
        }

        let json = String::from_utf8(store.0["viewer.json"].clone()).unwrap();
        assert!(json.contains("\"date\": \"20261204-120000\""));
        assert!(json.contains("\"tileCount\": 48"));
        assert!(json.contains("\"level\": \"L1\""));
        assert!(json.contains("\"level\": \"L2\""));

        let js = String::from_utf8(store.0["viewer-config.js"].clone()).unwrap();
        assert!(js.starts_with("window.VIEWER_CONFIG = "));
    }
}
