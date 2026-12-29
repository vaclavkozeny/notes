use drawing::format::{DrawingFile, Encoding, FormatError};
use proptest::prelude::*;
use serde_json::{Value, json};

// Generated with the original JavaScript lz-string 1.5.0, not with our encoder.
const COMPRESSED: &str = include_str!("fixtures/synthetic-states.compressed.excalidraw.md");
const PLAIN: &str = include_str!("fixtures/synthetic-states.json.excalidraw.md");

#[test]
fn untouched_file_is_byte_identical() {
    for (raw, encoding) in [
        (COMPRESSED, Encoding::CompressedJson),
        (PLAIN, Encoding::Json),
    ] {
        let file = DrawingFile::parse(raw).unwrap();
        assert_eq!(file.encoding(), encoding);
        assert_eq!(file.scene["elements"].as_array().unwrap().len(), 23);
        assert_eq!(file.to_text().unwrap(), raw);
    }
}

/// Change and revert, forcing a full re-encode. The output must match what the
/// JavaScript implementation wrote, byte for byte.
#[test]
fn re_encoding_matches_the_javascript_writer() {
    for raw in [COMPRESSED, PLAIN] {
        let mut file = DrawingFile::parse(raw).unwrap();
        let x = file.scene["elements"][0]["x"].clone();
        file.scene["elements"][0]["x"] = json!(1234);
        let changed = file.to_text().unwrap();
        assert_ne!(changed, raw);

        let mut reopened = DrawingFile::parse(&changed).unwrap();
        assert_eq!(reopened.scene, file.scene);
        reopened.scene["elements"][0]["x"] = x;
        assert!(reopened.to_text().unwrap() == raw, "output differs");
    }
}

#[test]
fn edit_touches_only_the_payload() {
    let mut file = DrawingFile::parse(COMPRESSED).unwrap();
    file.scene["elements"][0]["y"] = json!(5);
    let changed = file.to_text().unwrap();
    let head = COMPRESSED.find("```compressed-json").unwrap();
    assert_eq!(changed[..head], COMPRESSED[..head]);
    assert!(changed.ends_with("\n```\n%%"));
}

#[test]
fn crlf_survives() {
    let raw = COMPRESSED.replace('\n', "\r\n");
    let mut file = DrawingFile::parse(&raw).unwrap();
    assert_eq!(file.to_text().unwrap(), raw);
    file.scene["elements"][0]["y"] = json!(5);
    let changed = file.to_text().unwrap();
    assert_eq!(
        changed.matches('\n').count(),
        changed.matches("\r\n").count()
    );
    assert_eq!(DrawingFile::parse(&changed).unwrap().scene, file.scene);
}

#[test]
fn broken_files_are_errors() {
    assert!(matches!(
        DrawingFile::parse("# note\n"),
        Err(FormatError::MissingDrawing)
    ));
    assert!(matches!(
        DrawingFile::parse("## Drawing\n```json\n{}"),
        Err(FormatError::UnterminatedDrawing)
    ));
    assert!(DrawingFile::parse("## Drawing\n```json\n{\n```\n").is_err());
    assert!(DrawingFile::parse("## Drawing\n```compressed-json\n!!\n```\n").is_err());
}

fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<f64>()
            .prop_filter("finite", |n| n.is_finite())
            .prop_map(Value::from),
        any::<String>().prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 48, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::from),
            prop::collection::vec((any::<String>(), inner), 0..6)
                .prop_map(|pairs| Value::Object(pairs.into_iter().collect())),
        ]
    })
}

proptest! {
    #[test]
    fn unknown_content_survives(extra in any_json()) {
        for raw in [COMPRESSED, PLAIN] {
            let mut file = DrawingFile::parse(raw).unwrap();
            file.scene["elements"][3]["customData"] = extra.clone();
            let text = file.to_text().unwrap();
            prop_assert_eq!(&DrawingFile::parse(&text).unwrap().scene, &file.scene);
        }
    }
}

/// Real files written by plugin 2.12.4.
#[test]
fn real_drawings_round_trip() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/vault/_graphics/Excalidraw"
    );
    for (name, shapes, arrows) in [
        ("Drawing 2026-11-17 11.26.14", ("rectangle", 3), 0),
        ("Drawing 2025-01-05 15.56.31", ("ellipse", 7), 8),
    ] {
        let raw = std::fs::read_to_string(format!("{dir}/{name}.excalidraw.md")).unwrap();
        let mut file = DrawingFile::parse(&raw).unwrap();
        assert_eq!(file.encoding(), Encoding::CompressedJson);
        assert!(file.to_text().unwrap() == raw, "{name}: untouched file");

        let count = |file: &DrawingFile, kind: &str| {
            let elements = file.scene["elements"].as_array().unwrap();
            let live = elements.iter().filter(|e| e["isDeleted"] != json!(true));
            live.filter(|e| e["type"] == kind).count()
        };
        assert_eq!(count(&file, shapes.0), shapes.1, "{name}");
        assert_eq!(count(&file, "arrow"), arrows, "{name}");

        let x = file.scene["elements"][0]["x"].clone();
        file.scene["elements"][0]["x"] = json!(1234);
        let mut reopened = DrawingFile::parse(&file.to_text().unwrap()).unwrap();
        assert_eq!(reopened.scene, file.scene, "{name}");
        reopened.scene["elements"][0]["x"] = x;
        assert!(reopened.to_text().unwrap() == raw, "{name}: re-encoded");
    }
}
