//! Tiny dependency-free JSON serializer and parser for `manifest.json`.

use std::collections::HashMap;
use std::fmt::Write as _;

use mapstitch_core::{Error, Link, Manifest, Offset, Result, Size, TileEntry, TileId, ZoomLevel};

/// Full `manifest.json` payload stored inside a capture folder.
#[derive(Debug, Clone, PartialEq)]
pub struct CaptureManifest {
    pub date: Option<String>,
    pub manifest: Manifest,
    pub links: Vec<Link>,
}

/// Serializes `CaptureManifest` to pretty-printed JSON.
pub fn encode_manifest_json(doc: &CaptureManifest) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{{");
    if let Some(date) = &doc.date {
        let _ = writeln!(out, "  \"date\": \"{}\",", escape_str(date));
    }
    let level_str = match doc.manifest.level {
        ZoomLevel::L1 => "L1",
        ZoomLevel::L2 => "L2",
    };
    let _ = writeln!(out, "  \"level\": \"{level_str}\",");
    let _ = writeln!(
        out,
        "  \"cropSize\": {{ \"width\": {}, \"height\": {} }},",
        doc.manifest.crop_size.width, doc.manifest.crop_size.height
    );

    let _ = writeln!(out, "  \"tiles\": [");
    for (idx, t) in doc.manifest.tiles.iter().enumerate() {
        let comma = if idx + 1 < doc.manifest.tiles.len() {
            ","
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "    {{ \"id\": {{ \"row\": {}, \"col\": {} }}, \"file\": \"{}\" }}{comma}",
            t.id.row,
            t.id.col,
            escape_str(&t.file)
        );
    }
    let _ = writeln!(out, "  ],");

    let _ = writeln!(out, "  \"links\": [");
    for (idx, l) in doc.links.iter().enumerate() {
        let comma = if idx + 1 < doc.links.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{ \"a\": {{ \"row\": {}, \"col\": {} }}, \"b\": {{ \"row\": {}, \"col\": {} }}, \"offset\": {{ \"dx\": {}, \"dy\": {} }}, \"score\": {:.6}, \"confident\": {} }}{comma}",
            l.a.row, l.a.col, l.b.row, l.b.col, l.offset.dx, l.offset.dy, l.score, l.confident
        );
    }
    let _ = writeln!(out, "  ]");
    let _ = write!(out, "}}");
    out
}

/// Parses `manifest.json` bytes into a [`CaptureManifest`].
pub fn decode_manifest_json(text: &str) -> Result<CaptureManifest> {
    let mut parser = JsonParser::new(text);
    let root = parser.parse_value()?;
    parser.skip_ws();
    if !parser.is_eof() {
        return Err(Error::Invalid("trailing data in manifest.json".into()));
    }

    let obj = root
        .as_object()
        .ok_or_else(|| Error::Invalid("manifest.json root must be an object".into()))?;

    let date = match obj.get("date") {
        Some(JsonValue::String(s)) => Some(s.clone()),
        Some(JsonValue::Null) | None => None,
        Some(_) => return Err(Error::Invalid("manifest.date must be a string".into())),
    };

    let level = match obj
        .get("level")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| Error::Invalid("manifest.level missing".into()))?
    {
        "L1" => ZoomLevel::L1,
        "L2" => ZoomLevel::L2,
        other => return Err(Error::Invalid(format!("unknown zoom level: {other}"))),
    };

    let crop_obj = obj
        .get("cropSize")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| Error::Invalid("manifest.cropSize missing".into()))?;
    let crop_size = Size::new(get_u32(crop_obj, "width")?, get_u32(crop_obj, "height")?);

    let tiles_arr = obj
        .get("tiles")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| Error::Invalid("manifest.tiles missing".into()))?;
    let mut tiles = Vec::with_capacity(tiles_arr.len());
    for item in tiles_arr {
        let tobj = item
            .as_object()
            .ok_or_else(|| Error::Invalid("tile entry must be an object".into()))?;
        let id = parse_tile_id(
            tobj.get("id")
                .and_then(JsonValue::as_object)
                .ok_or_else(|| Error::Invalid("tile.id missing".into()))?,
        )?;
        let file = tobj
            .get("file")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| Error::Invalid("tile.file missing".into()))?
            .to_string();
        tiles.push(TileEntry { id, file });
    }

    let links = match obj.get("links") {
        None => Vec::new(),
        Some(v) => {
            let arr = v
                .as_array()
                .ok_or_else(|| Error::Invalid("manifest.links must be an array".into()))?;
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let lobj = item
                    .as_object()
                    .ok_or_else(|| Error::Invalid("link must be an object".into()))?;
                let a = parse_tile_id(
                    lobj.get("a")
                        .and_then(JsonValue::as_object)
                        .ok_or_else(|| Error::Invalid("link.a missing".into()))?,
                )?;
                let b = parse_tile_id(
                    lobj.get("b")
                        .and_then(JsonValue::as_object)
                        .ok_or_else(|| Error::Invalid("link.b missing".into()))?,
                )?;
                let off_obj = lobj
                    .get("offset")
                    .and_then(JsonValue::as_object)
                    .ok_or_else(|| Error::Invalid("link.offset missing".into()))?;
                let offset = Offset::new(get_i32(off_obj, "dx")?, get_i32(off_obj, "dy")?);
                let score = get_f64(lobj, "score")? as f32;
                let confident = lobj
                    .get("confident")
                    .and_then(JsonValue::as_bool)
                    .ok_or_else(|| Error::Invalid("link.confident missing".into()))?;
                out.push(Link {
                    a,
                    b,
                    offset,
                    score,
                    confident,
                });
            }
            out
        }
    };

    Ok(CaptureManifest {
        date,
        manifest: Manifest {
            level,
            crop_size,
            tiles,
        },
        links,
    })
}

fn parse_tile_id(obj: &HashMap<String, JsonValue>) -> Result<TileId> {
    Ok(TileId {
        row: get_u32(obj, "row")?,
        col: get_u32(obj, "col")?,
    })
}

fn get_u32(obj: &HashMap<String, JsonValue>, key: &str) -> Result<u32> {
    let v = get_f64(obj, key)?;
    if v < 0.0 || v.fract() != 0.0 || v > u32::MAX as f64 {
        return Err(Error::Invalid(format!("field {key} is not a valid u32")));
    }
    Ok(v as u32)
}

fn get_i32(obj: &HashMap<String, JsonValue>, key: &str) -> Result<i32> {
    let v = get_f64(obj, key)?;
    if v.fract() != 0.0 || v < i32::MIN as f64 || v > i32::MAX as f64 {
        return Err(Error::Invalid(format!("field {key} is not a valid i32")));
    }
    Ok(v as i32)
}

fn get_f64(obj: &HashMap<String, JsonValue>, key: &str) -> Result<f64> {
    obj.get(key)
        .and_then(JsonValue::as_f64)
        .ok_or_else(|| Error::Invalid(format!("missing or non-numeric field {key}")))
}

fn escape_str(s: &str) -> String {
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

enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(HashMap<String, JsonValue>),
}

impl JsonValue {
    fn as_object(&self) -> Option<&HashMap<String, JsonValue>> {
        match self {
            JsonValue::Object(m) => Some(m),
            _ => None,
        }
    }
    fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(a) => Some(a),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s),
            _ => None,
        }
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            JsonValue::Number(n) => Some(*n),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<JsonValue> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(JsonValue::String),
            Some(b't') => {
                self.expect_bytes(b"true")?;
                Ok(JsonValue::Bool(true))
            }
            Some(b'f') => {
                self.expect_bytes(b"false")?;
                Ok(JsonValue::Bool(false))
            }
            Some(b'n') => {
                self.expect_bytes(b"null")?;
                Ok(JsonValue::Null)
            }
            Some(b'-' | b'0'..=b'9') => self.parse_number().map(JsonValue::Number),
            other => Err(Error::Invalid(format!(
                "unexpected JSON token at {}: {:?}",
                self.pos,
                other.map(char::from)
            ))),
        }
    }

    fn expect_bytes(&mut self, lit: &[u8]) -> Result<()> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(Error::Invalid(format!(
                "expected {:?} at {}",
                std::str::from_utf8(lit).unwrap_or(""),
                self.pos
            )))
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue> {
        self.pos += 1; // '{'
        let mut map = HashMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(Error::Invalid(format!("expected ':' at {}", self.pos)));
            }
            self.pos += 1;
            let val = self.parse_value()?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => {
                    return Err(Error::Invalid(format!(
                        "expected ',' or '}}' at {}",
                        self.pos
                    )));
                }
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue> {
        self.pos += 1; // '['
        let mut arr = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(arr));
        }
        loop {
            arr.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(arr));
                }
                _ => {
                    return Err(Error::Invalid(format!(
                        "expected ',' or ']' at {}",
                        self.pos
                    )));
                }
            }
        }
    }

    fn parse_string(&mut self) -> Result<String> {
        if self.peek() != Some(b'"') {
            return Err(Error::Invalid(format!("expected '\"' at {}", self.pos)));
        }
        self.pos += 1;
        let start = self.pos;
        let mut out = String::new();
        let mut chunk_start = start;
        while let Some(b) = self.peek() {
            if b == b'"' {
                let tail = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                    .map_err(|_| Error::Invalid("invalid UTF-8 in JSON string".into()))?;
                out.push_str(tail);
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                let prefix = std::str::from_utf8(&self.bytes[chunk_start..self.pos])
                    .map_err(|_| Error::Invalid("invalid UTF-8 in JSON string".into()))?;
                out.push_str(prefix);
                self.pos += 1;
                let esc = self
                    .peek()
                    .ok_or_else(|| Error::Invalid("unterminated escape".into()))?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    _ => {
                        return Err(Error::Invalid(format!(
                            "unsupported escape \\{}",
                            esc as char
                        )));
                    }
                }
                chunk_start = self.pos;
            } else {
                self.pos += 1;
            }
        }
        Err(Error::Invalid("unterminated JSON string".into()))
    }

    fn parse_number(&mut self) -> Result<f64> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| Error::Invalid("invalid number".into()))?;
        s.parse::<f64>()
            .map_err(|_| Error::Invalid(format!("invalid JSON number: {s}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_json_round_trip() {
        let doc = CaptureManifest {
            date: Some("20261204-134236".into()),
            manifest: Manifest {
                level: ZoomLevel::L2,
                crop_size: Size::new(800, 600),
                tiles: vec![
                    TileEntry {
                        id: TileId { row: 0, col: 0 },
                        file: "tiles/r000_c000.bmp".into(),
                    },
                    TileEntry {
                        id: TileId { row: 0, col: 1 },
                        file: "tiles/r000_c001.bmp".into(),
                    },
                ],
            },
            links: vec![Link {
                a: TileId { row: 0, col: 0 },
                b: TileId { row: 0, col: 1 },
                offset: Offset::new(520, -2),
                score: 0.96875,
                confident: true,
            }],
        };

        let json = encode_manifest_json(&doc);
        let decoded = decode_manifest_json(&json).expect("decode manifest");
        assert_eq!(decoded.date, doc.date);
        assert_eq!(decoded.manifest, doc.manifest);
        assert_eq!(decoded.links.len(), 1);
        assert_eq!(decoded.links[0].offset, Offset::new(520, -2));
        assert!((decoded.links[0].score - 0.96875).abs() < 1e-5);
        assert!(decoded.links[0].confident);
    }

    #[test]
    fn rejects_malformed_manifest_json() {
        assert!(matches!(decode_manifest_json("{"), Err(Error::Invalid(_))));
        assert!(matches!(
            decode_manifest_json(r#"{"level":"L3"}"#),
            Err(Error::Invalid(_))
        ));
    }
}
