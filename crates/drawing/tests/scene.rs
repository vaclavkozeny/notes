use std::collections::HashSet;

use drawing::binding::{self, Binding};
use drawing::element::{Element, Kind};
use drawing::format::{DrawingFile, empty_file};
use drawing::geometry::{Form, Point, Rect, point};
use drawing::scene::{Change, End, Layer, Scene, Style};
use proptest::prelude::*;

const STATES: &str = include_str!(
    "../../../fixtures/vault/_graphics/Excalidraw/Drawing 2025-01-05 15.56.31.excalidraw.md"
);
const MONITORS: &str = include_str!(
    "../../../fixtures/vault/_graphics/Excalidraw/Drawing 2026-11-17 11.26.14.excalidraw.md"
);

/// Good enough instead of a real font.
fn measure(text: &str, size: f64) -> f64 {
    text.chars().count() as f64 * size * 0.5
}

fn set(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

/// Shape with the given text inside.
fn shape(scene: &Scene, text: &str) -> Element {
    let label = scene
        .elements()
        .find(|e| e.text.as_ref().is_some_and(|t| t.shown == text))
        .unwrap();
    let container = label.text.as_ref().unwrap().container.clone().unwrap();
    scene.get(&container).unwrap().clone()
}

fn arrows(scene: &Scene) -> Vec<Element> {
    let arrows = scene.elements().filter(|e| e.kind == Kind::Arrow);
    arrows.cloned().collect()
}

/// Every attached end is where its binding says.
fn check_ends(scene: &Scene) {
    for arrow in arrows(scene) {
        let last = arrow.points.len() - 1;
        let ends = [(&arrow.start, 0, 1), (&arrow.end, last, last - 1)];
        for (binding, end, neighbor) in ends {
            let Some(binding) = binding else { continue };
            let outline = scene.get(&binding.element).unwrap().outline().unwrap();
            let distance = outline.distance(arrow.points[end]);
            assert!(
                distance < binding.gap + 3.,
                "{}: {distance} from the outline",
                arrow.id
            );
            let expected = binding::end_point(&outline, binding, arrow.points[neighbor]);
            let error = expected.distance(arrow.points[end]);
            assert!(error < 0.1, "{}: {error} from where it belongs", arrow.id);
        }
    }
}

#[test]
fn files_survive() {
    for raw in [STATES, MONITORS] {
        let mut scene = Scene::parse(raw).unwrap();
        assert_eq!(scene.to_text().unwrap(), raw);
        // There and back again is not a change of the content.
        let id = scene.elements().next().unwrap().id.clone();
        scene.begin();
        scene.move_by(&set(&[&id]), point(10., 0.));
        scene.commit();
        assert_ne!(scene.to_text().unwrap(), raw);
        assert!(scene.undo());
        assert_eq!(scene.to_text().unwrap(), raw);
    }
}

#[test]
fn our_ends_match_excalidraw() {
    // Ends computed from stored bindings are the stored ends.
    let scene = Scene::parse(STATES).unwrap();
    let mut count = 0;
    for arrow in arrows(&scene) {
        for (binding, end, from) in [(&arrow.start, 0, 1), (&arrow.end, 1, 0)] {
            let binding = binding.as_ref().unwrap();
            let outline = scene.get(&binding.element).unwrap().outline().unwrap();
            let p = binding::end_point(&outline, binding, arrow.points[from]);
            let error = p.distance(arrow.points[end]);
            assert!(error < 1.5, "{}: {error}", arrow.id);
            count += 1;
        }
    }
    assert_eq!(count, 16);
}

#[test]
fn arrows_follow_a_moved_shape() {
    let mut scene = Scene::parse(STATES).unwrap();
    let old = Scene::parse(STATES).unwrap();
    let waiting = shape(&scene, "Waiting");
    scene.begin();
    scene.move_by(&set(&[&waiting.id]), point(-70., 45.));
    scene.commit();
    check_ends(&scene);

    let is_attached = |arrow: &Element| {
        [&arrow.start, &arrow.end]
            .into_iter()
            .flatten()
            .any(|b| b.element == waiting.id)
    };
    let attached: Vec<_> = arrows(&old).into_iter().filter(is_attached).collect();
    assert_eq!(attached.len(), 6);
    let label = scene.text_of(&waiting.id).unwrap().id.clone();
    let mut changed: HashSet<String> = attached.iter().map(|a| a.id.clone()).collect();
    changed.extend([waiting.id.clone(), label.clone()]);
    for (a, b) in old.elements().zip(scene.elements()) {
        assert_eq!(a != b, changed.contains(&a.id), "{}", a.id);
        assert_eq!((&a.start, &a.end), (&b.start, &b.end));
    }
    let moved = scene.get(&label).unwrap().rect.origin() - old.get(&label).unwrap().rect.origin();
    assert!(moved.distance(point(-70., 45.)) < 1e-9);

    // Two opposite arrows between the same shapes stay apart.
    for other in ["Running", "Swapped"] {
        let other = shape(&scene, other);
        let pair: Vec<_> = arrows(&scene)
            .into_iter()
            .filter(|a| is_attached(a))
            .filter(|a| {
                [&a.start, &a.end]
                    .into_iter()
                    .flatten()
                    .any(|b| b.element == other.id)
            })
            .collect();
        assert_eq!(pair.len(), 2);
        let middle = |arrow: &Element| arrow.points[0].lerp(arrow.points[1], 0.5);
        assert!(middle(&pair[0]).distance(middle(&pair[1])) > 5.);
    }

    // The file still says the same about everything else.
    let text = scene.to_text().unwrap();
    let start = |text: &str| text.find("## Drawing").unwrap();
    assert_eq!(text[..start(&text)], STATES[..start(STATES)]);
    let (new, old) = (
        DrawingFile::parse(&text).unwrap(),
        DrawingFile::parse(STATES).unwrap(),
    );
    assert_eq!(new.scene["appState"], old.scene["appState"]);
    let pairs = new.scene["elements"]
        .as_array()
        .unwrap()
        .iter()
        .zip(old.scene["elements"].as_array().unwrap());
    for (new, old) in pairs {
        let keys =
            |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(new), keys(old));
        if !changed.contains(new["id"].as_str().unwrap()) {
            assert_eq!(new, old);
        }
    }
}

#[test]
fn resizing_and_deleting() {
    let mut scene = Scene::parse(STATES).unwrap();
    let waiting = shape(&scene, "Waiting");
    let ids = set(&[&waiting.id]);
    let to = Rect {
        w: waiting.rect.w * 1.8,
        h: waiting.rect.h * 0.7,
        ..waiting.rect
    };
    scene.resize(&ids, waiting.rect, to, &measure);
    assert_eq!(scene.get(&waiting.id).unwrap().rect.w, to.w);
    check_ends(&scene);
    let label = scene.text_of(&waiting.id).unwrap().rect.center();
    assert!(label.distance(scene.get(&waiting.id).unwrap().rect.center()) < 1e-6);

    scene.begin();
    scene.delete(&ids);
    scene.commit();
    // The shape and its text are gone, arrows stay without it.
    assert_eq!(scene.elements().count(), 20);
    assert_eq!(arrows(&scene).len(), 8);
    let is_left = |a: &Element| {
        [&a.start, &a.end]
            .into_iter()
            .flatten()
            .any(|b| b.element == waiting.id)
    };
    assert!(!arrows(&scene).iter().any(is_left));
    let text = scene.to_text().unwrap();
    assert!(!text.contains("Waiting ^") && text.contains("Running ^QccifoZP\n\nBlocked ^"));
    assert!(
        !DrawingFile::parse(&text)
            .unwrap()
            .scene
            .to_string()
            .contains(&waiting.id)
    );
    scene.undo();
    assert_eq!(arrows(&scene).iter().filter(|a| is_left(a)).count(), 6);
}

#[test]
fn a_new_drawing() {
    let raw = empty_file();
    let mut scene = Scene::parse(&raw).unwrap();
    assert_eq!(scene.to_text().unwrap(), raw);
    let style = Style::default();
    let rect = |x: f64| Rect {
        x,
        y: 0.,
        w: 100.,
        h: 60.,
    };
    let a = scene.add_shape(Form::Rectangle, rect(0.), &style);
    let b = scene.add_shape(Form::Diamond, rect(300.), &style);
    let arrow = scene.add_line(true, point(110., 25.), point(290., 35.), &style);
    assert_eq!(scene.bind_target(point(110., 25.), 1.).unwrap().id, a);
    assert!(scene.bind_target(point(200., 25.), 1.).is_none());
    scene.set_end(&arrow, End::Start, point(110., 25.), Some(&a));
    scene.set_end(&arrow, End::End, point(290., 35.), Some(&b));
    check_ends(&scene);
    let long = "dlouhý text který se musí zalomit";
    let text = scene
        .write_text(None, Some(&a), Point::default(), long, &style, &measure)
        .unwrap();
    assert_eq!(text.len(), 8);
    let label = scene.get(&text).unwrap();
    assert!(label.text.as_ref().unwrap().shown.contains('\n'));
    // The shape has grown around the text and the arrow knows.
    assert!(scene.get(&a).unwrap().rect.h > 60.);
    assert!(scene.get(&a).unwrap().rect.contains_rect(&label.rect));
    check_ends(&scene);
    scene.write_text(None, None, point(5., 300.), "volný", &style, &measure);

    let saved = scene.to_text().unwrap();
    assert!(saved.contains(&format!("## Text Elements\n{long} ^{text}\n\nvolný ^")));
    assert!(saved.contains("```json\n{\n\t\"type\": \"excalidraw\""));
    let again = Scene::parse(&saved).unwrap();
    assert!(again.elements().eq(scene.elements()));
    // Links on both sides.
    let json = &DrawingFile::parse(&saved).unwrap().scene["elements"];
    assert_eq!(json[0]["boundElements"][0]["id"], arrow.as_str());
    assert_eq!(json[0]["boundElements"][1]["id"], text.as_str());

    // Moving only the arrow releases it on both sides.
    scene.move_by(&set(&[&arrow]), point(0., 200.));
    assert!(arrows(&scene)[0].start.is_none() && arrows(&scene)[0].end.is_none());
    let json = DrawingFile::parse(&scene.to_text().unwrap()).unwrap();
    assert_eq!(
        json.scene["elements"][0]["boundElements"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn layers_styles_and_copies() {
    let mut scene = Scene::parse(STATES).unwrap();
    let waiting = shape(&scene, "Waiting");
    let ids = set(&[&waiting.id]);
    let index = |scene: &Scene| {
        let file = DrawingFile::parse(&scene.to_text().unwrap()).unwrap();
        let elements = file.scene["elements"].as_array().unwrap().clone();
        elements
            .iter()
            .map(|e| e["index"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    for layer in [Layer::Front, Layer::Back, Layer::Forward, Layer::Backward] {
        scene.reorder(&ids, layer);
        assert!(index(&scene).is_sorted(), "{layer:?}");
    }
    scene.style(&ids, &Change::Fill("#ffc9c9".into()), &measure);
    scene.style(&ids, &Change::FontSize(28.), &measure);
    assert_eq!(
        scene.get(&waiting.id).unwrap().fill,
        Some([255, 201, 201, 255])
    );
    assert_eq!(
        scene
            .text_of(&waiting.id)
            .unwrap()
            .text
            .as_ref()
            .unwrap()
            .size,
        28.
    );

    let running = shape(&scene, "Running");
    let mut all = set(&[&waiting.id, &running.id]);
    all.extend(arrows(&scene).into_iter().map(|a| a.id));
    let count = scene.elements().count();
    let copied = scene.copy(&all);
    let pasted = scene.paste(&copied, None).unwrap();
    // Two shapes, their texts and all arrows.
    assert_eq!((pasted.len(), scene.elements().count()), (12, count + 12));
    let file = DrawingFile::parse(&scene.to_text().unwrap()).unwrap();
    for element in &file.scene["elements"].as_array().unwrap()[count..] {
        let json = element.to_string();
        // Nothing points to the originals.
        assert!(
            scene
                .elements()
                .take(count)
                .all(|old| !json.contains(&old.id)),
            "{json}"
        );
    }
    assert!(index(&scene).is_sorted());
    assert!(scene.paste("obyčejný text", None).is_none());
}

#[test]
fn unknown_things_survive() {
    let raw = STATES.replace("```compressed-json", "```json");
    let scene = DrawingFile::parse(STATES).unwrap().scene;
    let mut scene = scene.clone();
    let elements = scene["elements"].as_array_mut().unwrap();
    let mut image = elements[0].clone();
    image["type"] = "image".into();
    image["id"] = "obrazek".into();
    image["fileId"] = "abc".into();
    image["boundElements"] = serde_json::Value::Null;
    elements.push(image.clone());
    elements[1]["customData"] = serde_json::json!({ "b": 1, "a": [null] });
    let start = raw.find("```json").unwrap() + 8;
    let end = raw.rfind("```").unwrap();
    let raw = format!("{}{scene}\n{}", &raw[..start], &raw[end..]);
    let mut scene = Scene::parse(&raw).unwrap();
    assert_eq!(scene.to_text().unwrap(), raw);
    let everything: HashSet<_> = scene.elements().map(|e| e.id.clone()).collect();
    assert!(
        !scene
            .inside(scene.bounds().unwrap().grown(1.))
            .contains("obrazek")
    );
    let first = everything.iter().find(|id| *id == "FZr7JMfT").unwrap();
    scene.move_by(&set(&[first]), point(1., 1.));
    let saved = DrawingFile::parse(&scene.to_text().unwrap()).unwrap().scene;
    assert_eq!(saved["elements"][22], image);
    assert_eq!(
        saved["elements"][1]["customData"].to_string(),
        r#"{"b":1,"a":[null]}"#
    );
}

#[test]
fn lines_bend_and_straighten() {
    let mut scene = Scene::parse(STATES).unwrap();
    let id = arrows(&scene)[0].id.clone();
    let line = |scene: &Scene| scene.get(&id).unwrap().clone();
    let old = line(&scene);
    let (inner, middles) = old.bends();
    assert_eq!((inner.len(), middles.len()), (0, 1));
    let place = middles[0] + point(30., 40.);
    scene.insert_point(&id, 0, place);
    let bent = line(&scene);
    assert_eq!(bent.points.len(), 3);
    assert!(bent.points[1].distance(place) < 1e-6);
    assert!(bent.start.is_some() && bent.end.is_some());
    check_ends(&scene);
    let (inner, middles) = bent.bends();
    assert!(inner[0].distance(place) < 1e-6 && middles.len() == 2);
    scene.move_point(&id, 1, place + point(5., 5.));
    assert!(line(&scene).points[1].distance(place + point(5., 5.)) < 1e-6);
    check_ends(&scene);
    // The bend stays when a shape moves.
    let shape = bent.end.unwrap().element;
    scene.move_by(&set(&[&shape]), point(60., 20.));
    assert!(line(&scene).points[1].distance(place + point(5., 5.)) < 1e-6);
    check_ends(&scene);
    // Ends are not inner points.
    scene.remove_point(&id, 0);
    scene.remove_point(&id, 2);
    assert_eq!(line(&scene).points.len(), 3);
    scene.remove_point(&id, 1);
    assert_eq!(line(&scene).points.len(), 2);
}

#[test]
fn right_angled_arrows_become_free() {
    let mut scene = Scene::parse(&empty_file()).unwrap();
    let json = r#"{"type":"excalidraw/clipboard","elements":[{"id":"a","type":"arrow",
        "x":0,"y":0,"width":100,"height":50,"angle":0,"elbowed":true,"roundness":null,
        "fixedSegments":[{"index":2}],"startIsSpecial":false,"groupIds":[],"mystery":7,
        "points":[[0,0],[50,0],[50,50],[100,50]],"startBinding":null,"endBinding":null}]}"#;
    let id = scene.paste(json, None).unwrap().into_iter().next().unwrap();
    let origin = scene.get(&id).unwrap().points[0];
    scene.insert_point(&id, 1, origin + point(70., 25.));
    let line = scene.get(&id).unwrap();
    assert!(!line.elbowed);
    let points: Vec<_> = line.points.iter().map(|p| *p - origin).collect();
    let wanted = [(0., 0.), (50., 0.), (70., 25.), (50., 50.), (100., 50.)];
    assert_eq!(points, wanted.map(|(x, y)| point(x, y)));
    let text = scene.copy(&set(&[&id]));
    assert!(text.contains(r#""fixedSegments":null"#) && text.contains(r#""mystery":7"#));
}

proptest! {
    #[test]
    fn arrows_hold_wherever_shapes_go(
        moves in prop::collection::vec((0usize..7, -300f64..300., -300f64..300.), 1..8),
    ) {
        let mut scene = Scene::parse(STATES).unwrap();
        let shapes: Vec<Element> = scene.elements().filter(|e| e.outline().is_some()).cloned().collect();
        for (ix, x, y) in moves {
            scene.move_by(&set(&[&shapes[ix].id]), point(x, y));
        }
        for arrow in arrows(&scene) {
            let ends = [(&arrow.start, 0), (&arrow.end, 1)];
            let outline = |b: &Option<Binding>| {
                scene.get(&b.as_ref().unwrap().element).unwrap().outline().unwrap()
            };
            let (a, b) = (outline(&arrow.start), outline(&arrow.end));
            // Overlapping shapes have no sensible arrow between them.
            let distance = a.rect.center().distance(b.rect.center());
            if distance < 220. {
                continue;
            }
            for (binding, ix) in ends {
                let distance = outline(binding).distance(arrow.points[ix]);
                let gap = binding.as_ref().unwrap().gap;
                prop_assert!(distance < gap + 5., "{} {}", arrow.id, distance);
            }
        }
    }
}
