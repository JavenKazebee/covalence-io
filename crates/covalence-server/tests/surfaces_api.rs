//! Surfaces and components over HTTP, and
//! the web surface's WebSocket, against the real server, the real Deno
//! plugin host and two Videohubs in simulate mode. Needs `deno` on the PATH.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use covalence_core::component::Component;
use covalence_core::surface::Surface;
use covalence_server::{App, Config};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

mod common;
use common::Server;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const WAIT: Duration = Duration::from_secs(10);
const KEY: u32 = 144;

/// Creates a Videohub connection and waits for its simulator's state.
async fn videohub(server: &Server, alias: &str) -> String {
    let (status, conn) = server
        .post(
            "/connections",
            json!({ "plugin": "io.covalence.videohub", "alias": alias, "config": { "host": "h" } }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{conn}");
    let path = format!("{alias}.outputs[1].source");
    server.eventually(WAIT, &path, || server.value(&path)).await;
    conn["id"].as_str().unwrap().to_owned()
}

/// Creates an entity and returns it as stored.
async fn create(server: &Server, uri: &str, kind: &str, body: Value) -> Value {
    let (status, saved) = server.post(uri, body).await;
    assert_eq!(status, StatusCode::CREATED, "POST {uri}: {saved}");
    saved[kind].clone()
}

/// The `{path, code}` of each error in a `422`.
fn codes(body: &Value) -> Vec<(Value, String)> {
    body["errors"]
        .as_array()
        .unwrap_or_else(|| panic!("no errors in {body}"))
        .iter()
        .map(|e| (e["path"].clone(), e["code"].as_str().unwrap().to_owned()))
        .collect()
}

fn id(entity: &Value) -> &str {
    entity["id"].as_str().unwrap()
}

/// A page of the virtual deck's 15 keys.
fn deck_page(name: &str) -> Value {
    Server::page(name, json!(keys(15)))
}

/// `k0` … `k<n - 1>`, 5 to a row, each `momentary` with an `image`.
fn keys(n: u32) -> Vec<Value> {
    (0..n)
        .map(|k| {
            json!({
                "id": format!("k{k}"), "at": { "x": k % 5, "y": k / 5 },
                "inputs": ["momentary"], "outputs": ["image"],
            })
        })
        .collect()
}

/// The label of `control`, from a connection's value.
fn label_of(control: &str, conn: &str) -> Value {
    json!({
        "control": control,
        "props": { "label": { "ref": { "conn": conn, "path": ["outputs", 1, "source"] } } },
    })
}

/// Puts a component back with `edit` made to it.
async fn edit(
    server: &Server,
    component: &str,
    edit: impl FnOnce(&mut Value),
) -> (StatusCode, Value) {
    let uri = format!("/components/{component}");
    let mut c = server.get(&uri).await;
    edit(&mut c);
    server.put(&uri, c).await
}

#[tokio::test(flavor = "multi_thread")]
async fn surfaces_components_and_bindings_are_validated_and_stored() {
    let server = Server::start();

    // Components: a slug from the name, and each control listed once.
    let cams = create(&server, "/components", "component", deck_page("Cameras")).await;
    assert_eq!(cams["slug"], "cameras");
    let mut twice = deck_page("Bad");
    twice["controls"][1]["id"] = json!("k0");
    let (status, body) = server.post("/components", twice).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        codes(&body),
        [(json!(["controls", 1, "id"]), "duplicateControl".into())]
    );
    let (status, body) = server
        .post(
            "/components",
            json!({ "name": "Cams", "slug": "cameras", "controls": keys(15) }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(codes(&body), [(json!(["slug"]), "duplicateSlug".into())]);
    let (status, body) = server.post("/components", json!({ "name": "x" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(codes(&body)[0].1, "invalid", "{body}");
    let (status, body) = server
        .post(
            "/components",
            json!({ "name": "Key", "controls": [{ "id": "key" }],
            "show": { "when": { "nav": "pop over" } } }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        codes(&body),
        [(json!(["show", "when", "nav"]), "invalid".into())]
    );
    // One that isn't shown is only used inside others.
    let key = create(
        &server,
        "/components",
        "component",
        json!({ "name": "Key", "controls": [{ "id": "key", "outputs": ["image"] }] }),
    )
    .await;

    // Surfaces: a start that exists and is shown.
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&cams) }),
    )
    .await;
    assert_eq!(deck["slug"], "fohDeck");
    for start in ["nope", id(&key)] {
        let (status, body) = server
            .post(
                "/surfaces",
                json!({ "name": "Other", "model": "virtual.deck15", "startComponent": start }),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            codes(&body),
            [(json!(["startComponent"]), "unknownComponent".into())]
        );
    }

    // Bindings: in a component, on one of its controls, one per control.
    let k14 = server
        .bind(
            id(&cams),
            json!({ "control": "k14", "props": { "label": { "expr": "'Hi'" } } }),
        )
        .await;
    for (control, code) in [("k14", "duplicateControl"), ("k15", "unknownControl")] {
        let (status, body) = edit(&server, id(&cams), |c| {
            c["bindings"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "id": "x", "control": control, "props": {} }))
        })
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{control}");
        assert_eq!(
            codes(&body),
            [(json!(["bindings", 1, "control"]), code.into())]
        );
    }
    let (status, body) = edit(&server, id(&cams), |c| {
        c["bindings"].as_array_mut().unwrap().push(k14.clone())
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        codes(&body)[0],
        (json!(["bindings", 1, "id"]), "invalid".into())
    );
    let (status, body) = server
        .try_bind(
            id(&cams),
            json!({ "control": "k0", "props": { "background": { "expr": "1 +", "fallback": "#000" } } }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(codes(&body)[0].1, "exprSyntax", "{body}");

    let audio = create(&server, "/components", "component", deck_page("Audio")).await;
    server
        .bind(id(&audio), json!({ "control": "k0", "props": {} }))
        .await;
    let stored = server.get(&format!("/components/{}", id(&cams))).await;
    assert_eq!(stored["bindings"], json!([k14]));
    assert!(stored["bindings"][0].get("layer").is_none(), "{stored}");
    let shown = server.get("/components?shown=true").await;
    assert_eq!(shown.as_array().unwrap().len(), 2, "{shown}");

    // A component can't drop a bound control, or the output its binding drives.
    let (status, body) = edit(&server, id(&cams), |c| c["controls"] = json!(keys(4))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        codes(&body),
        [(json!(["bindings", 0, "control"]), "unknownControl".into())]
    );
    let (status, body) = edit(&server, id(&cams), |c| {
        c["controls"][14]["outputs"] = json!([])
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        codes(&body),
        [(json!(["bindings", 0, "props", "label"]), "noOutput".into())]
    );

    // Flows save event triggers, checked against components.
    let control_flow = |component: &str| {
        json!({
            "name": "On press",
            "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "event", "from": { "component": component, "controls": "k3" }, "event": "press" }],
            "body": [{ "id": "s", "kind": "set", "path": "vars.pressed", "value": "true" }],
        })
    };
    let (status, body) = server.post("/flows", control_flow(id(&cams))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body) = server.post("/flows", control_flow("nope")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(codes(&body)[0].1, "unknownComponent", "{body}");

    // Navigating: state, unknown components, other groups, and nothing.
    let show = format!("/surfaces/{}/current", id(&deck));
    let (status, body) = server.post(&show, json!({ "component": id(&audio) })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        server.value("surface.fohDeck.current.main").await,
        Some(json!("audio"))
    );
    assert_eq!(body["group"], "main");
    for nope in ["nope", id(&key)] {
        let (status, body) = server.post(&show, json!({ "component": nope })).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], "unknownComponent");
    }
    let (status, body) = server
        .post(
            &show,
            json!({ "group": "popover", "component": id(&audio) }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["group"], "popover");
    assert_eq!(
        server.value("surface.fohDeck.current.popover").await,
        Some(json!("audio"))
    );
    let (status, body) = server
        .post(&show, json!({ "group": "pop over", "component": null }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "invalid");
    // It has never attached, so it has no controls to copy yet.
    let (status, _) = server
        .call(
            Method::GET,
            &format!("/surfaces/{}/controls", id(&deck)),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = server.post(&show, json!({ "component": null })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        server.value("surface.fohDeck.current.main").await,
        Some(json!(null))
    );
    let (status, _) = server
        .post("/surfaces/nope/current", json!({ "component": null }))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Deleting a component clears start components.
    assert_eq!(
        server.delete(&format!("/components/{}", id(&cams))).await,
        StatusCode::NO_CONTENT
    );
    let deck = server.get(&format!("/surfaces/{}", id(&deck))).await;
    assert!(deck.get("startComponent").is_none(), "{deck}");
    assert_eq!(
        server.delete(&format!("/components/{}", id(&cams))).await,
        StatusCode::NOT_FOUND
    );

    // Deleting a surface deletes its state.
    assert_eq!(
        server.delete(&format!("/surfaces/{}", id(&deck))).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(server.value("surface.fohDeck.current.main").await, None);
    assert_eq!(server.get("/surfaces").await, json!([]));

    server.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn surfaces_components_and_bindings_survive_a_restart() {
    let data = tempfile::tempdir().unwrap();
    let start = || {
        App::start(Config {
            data_dir: data.path().to_owned(),
            root: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
            plugins: Config::default_plugins(),
            deno: "deno".into(),
            devices: Default::default(),
        })
        .unwrap()
    };

    let app = start();
    let mut cameras = deck_page("Cameras");
    cameras["bindings"] =
        json!([{ "id": "b", "control": "k0", "props": { "label": { "expr": "'Hi'" } } }]);
    let (component, _) = app.save::<Component>(&cameras, None).await.unwrap();
    let (surface, _) = app
        .save::<Surface>(
            &json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": component.id }),
            None,
        )
        .await
        .unwrap();
    // What surfaces show is kept: one moved off its start component, and one with
    // no start component, shown something while detached.
    let (lights, _) = app
        .save::<Component>(&deck_page("Lights"), None)
        .await
        .unwrap();
    let (side, _) = app
        .save::<Surface>(
            &json!({ "name": "Side deck", "model": "virtual.deck15" }),
            None,
        )
        .await
        .unwrap();
    let system = covalence_core::journal::Origin::system;
    app.surfaces()
        .show(&surface.id, Some(&lights.id), system())
        .unwrap();
    app.surfaces()
        .show(&side.id, Some(&component.id), system())
        .unwrap();
    // A key held when the server stops.
    let link = app
        .surfaces()
        .attach(&surface.id, core_attach("fohDeck"))
        .unwrap();
    link.input
        .send(covalence_core::surface::Input {
            control: "k0".into(),
            kind: covalence_core::journal::InputKind::Down,
            value: None,
            ts: 1.0,
            echo: false,
        })
        .await
        .unwrap();
    let pressed = covalence_core::state::StatePath::new(
        "surface",
        ["fohDeck", "controls", "k0", "pressed"]
            .into_iter()
            .map(|k| covalence_protocol::state::PathSegment::Key(k.into()))
            .collect(),
    );
    let held = async {
        while app.core().shared().state.value(&pressed) != Some(true.into()) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(WAIT, held).await.unwrap();
    app.shutdown().await;
    // Kept until the end: dropping it detaches, which the stopped app would
    // still journal, racing the next one's writes to the same database.
    let _link = link;

    let app = start();
    assert_eq!(
        app.core().shared().state.value(&pressed),
        None,
        "input state isn't restored"
    );
    assert_eq!(
        app.components(),
        BTreeMap::from([
            (component.id.clone(), component.clone()),
            (lights.id.clone(), lights.clone())
        ])
    );
    assert_eq!(
        app.surface_entities(),
        BTreeMap::from([
            (surface.id.clone(), surface.clone()),
            (side.id.clone(), side.clone())
        ])
    );
    // Each shows what it showed last, not its start component, and says so in
    // state before it attaches.
    assert_eq!(app.surfaces().shown(&surface.id), Some(lights.id.clone()));
    assert_eq!(app.surfaces().shown(&side.id), Some(component.id.clone()));
    let current = |slug: &str| {
        app.core()
            .shared()
            .state
            .value(&covalence_core::state::StatePath::new(
                "surface",
                [slug, "current", "main"]
                    .into_iter()
                    .map(|k| covalence_protocol::state::PathSegment::Key(k.into()))
                    .collect(),
            ))
    };
    assert_eq!(current("sideDeck"), Some("cameras".into()));
    let side_link = app
        .surfaces()
        .attach(&side.id, core_attach("sideDeck"))
        .unwrap();
    assert_eq!(app.surfaces().shown(&side.id), Some(component.id.clone()));
    assert_eq!(current("sideDeck"), Some("cameras".into()));
    drop(side_link);
    // Shown components reach the core, which resolves them.
    assert_eq!(app.surfaces().components()[&component.id], component);
    assert_eq!(app.components()[&component.id].bindings.len(), 1);
    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bindings_preview_with_their_look_and_image() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;

    let preview =
        |binding: Value| server.post("/components/preview", json!({ "binding": binding }));
    let (status, body) = preview(json!({
        "control": "k0",
        "props": {
            "label": { "use": "template", "parts": ["Out 1: ", { "ref": { "conn": vh, "path": ["outputs", 1, "source"] } }] },
            "background": {
                "use": "rules",
                "rules": [{ "when": { "use": "compare", "input": { "ref": { "conn": vh, "path": ["outputs", 1, "source"] } }, "op": "==", "value": 1 }, "value": "#e02020" }],
                "else": "#333333",
            },
            "textColor": { "expr": "nope()", "fallback": "#ffff00" },
        },
    }))
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["look"],
        json!({ "label": "Out 1: 1", "textColor": "#ffff00", "background": "#e02020", "stale": false })
    );
    let label = &body["props"]["label"];
    assert_eq!(label["value"], "Out 1: 1");
    assert_eq!(label["reads"], json!(["vh.outputs[1].source"]));
    assert!(
        label["expr"]
            .as_str()
            .unwrap()
            .contains("vh.outputs[1].source"),
        "the compiled expression uses the alias: {label}"
    );
    let text_color = &body["props"]["textColor"];
    assert_eq!(text_color["value"], "#ffff00", "the fallback");
    assert!(
        text_color["error"].as_str().unwrap().contains("nope"),
        "{text_color}"
    );
    assert_eq!(text_color["expr"], "nope()");
    let png = BASE64.decode(body["image"].as_str().unwrap()).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    assert_eq!(png_size(&png), (KEY, KEY));

    // A `map` picks from a list of colours: source 1 of 0–12 is the first.
    let (status, body) = preview(json!({
        "control": "k1",
        "props": {
            "label": { "ref": { "conn": vh, "path": ["outputs", 1, "source"] } },
            "background": {
                "use": "map", "input": { "ref": { "conn": vh, "path": ["outputs", 1, "source"] } },
                "from": [0, 12], "to": ["#00ff00", "#ffff00", "#ff0000"],
            },
        },
    }))
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["look"]["label"], "1");
    assert_eq!(body["look"]["background"], "#00ff00");
    assert!(body["props"]["background"]["expr"].is_string(), "{body}");

    let (status, body) = server
        .post(
            "/components/preview",
            json!({ "binding": { "control": "k0", "props": {} }, "size": 72 }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["look"]["label"], "");
    let png = BASE64.decode(body["image"].as_str().unwrap()).unwrap();
    assert_eq!(png_size(&png), (72, 72));

    // A binding that doesn't parse is a 422, as on save.
    let (status, body) =
        preview(json!({ "control": "k0", "props": { "label": { "use": "nope" } } })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(codes(&body)[0].0, json!(["props", "label"]));

    server.stop().await;
}

/// A PNG's width and height, from its header.
fn png_size(png: &[u8]) -> (u32, u32) {
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

/// The virtual deck's attach, as the core takes it.
fn core_attach(slug: &str) -> covalence_core::surface::Attach {
    let mut params = attach(slug)["params"].clone();
    params.as_object_mut().unwrap().remove("surface");
    serde_json::from_value(params).unwrap()
}

/// The virtual deck's `surface.attach`.
fn attach(slug: &str) -> Value {
    let controls: Vec<Value> = (0..15)
        .map(|k| {
            json!({
                "id": format!("k{k}"), "at": { "x": k % 5, "y": k / 5 },
                "inputs": [{ "kind": "momentary" }],
                "outputs": [{ "kind": "image", "w": KEY, "h": KEY, "format": "png" }],
            })
        })
        .collect();
    json!({
        "method": "surface.attach",
        "params": {
            "surface": slug, "model": "virtual.deck15", "name": "Virtual deck",
            "controls": controls,
        },
    })
}

fn input(slug: &str, control: &str, kind: &str, ts: f64) -> Value {
    json!({
        "method": "surface.input",
        "params": { "surface": slug, "control": control, "kind": kind, "ts": ts },
    })
}

async fn connect(addr: &str, surface: &str) -> Socket {
    let url = format!("ws://{addr}/surface/{surface}");
    tokio_tungstenite::connect_async(&url).await.unwrap().0
}

async fn send(ws: &mut Socket, message: Value) {
    ws.send(Message::text(message.to_string())).await.unwrap();
}

/// The next `surface.draw`: `(control, base64 image)`.
async fn next_draw(ws: &mut Socket, slug: &str) -> (String, String) {
    let read = async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(text))) => {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    assert_eq!(message["method"], "surface.draw", "{message}");
                    let params = &message["params"];
                    assert_eq!(params["surface"], slug);
                    assert_eq!(params["format"], "png");
                    return (
                        params["control"].as_str().unwrap().to_owned(),
                        params["image"].as_str().unwrap().to_owned(),
                    );
                }
                Some(Ok(_)) => {}
                other => panic!("socket ended waiting for a draw: {other:?}"),
            }
        }
    };
    tokio::time::timeout(WAIT, read)
        .await
        .expect("timed out waiting for a draw")
}

/// Reads until the socket closes, and returns its close code and reason.
async fn closed(ws: &mut Socket) -> (CloseCode, String) {
    let read = async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(Some(frame)))) => {
                    return (frame.code, frame.reason.to_string());
                }
                Some(Ok(_)) => {}
                other => panic!("socket ended without a close frame: {other:?}"),
            }
        }
    };
    tokio::time::timeout(WAIT, read)
        .await
        .expect("timed out waiting for the socket to close")
}

/// A binding's previewed label and base64 image.
async fn previewed(server: &Server, binding: &Value) -> (Value, String) {
    let (status, body) = server
        .post("/components/preview", json!({ "binding": binding }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["look"]["label"].clone(),
        body["image"].as_str().unwrap().to_owned(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_surface_presses_routes_and_redraws() {
    let server = Server::start();
    let addr = server.listen().await;
    let vh = videohub(&server, "vh").await;
    let vh2 = videohub(&server, "vh2").await;

    let component = create(&server, "/components", "component", deck_page("Cameras")).await;
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&component) }),
    )
    .await;
    let k0 = server.bind(id(&component), label_of("k0", &vh)).await;
    server.bind(id(&component), label_of("k2", &vh2)).await;
    let (status, body) = server
        .post(
            "/flows",
            json!({
                "name": "Route on press",
                "enabled": true, "concurrency": "ignore",
                "triggers": [{ "kind": "event", "from": { "component": id(&component), "controls": "k1" }, "event": "press" }],
                "body": [{
                    "id": "route1", "kind": "action", "target": { "conn": vh },
                    "action": "route", "params": { "output": 1, "input": 3 },
                }],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    // Attaching: state, then every key drawn, the bound ones as previewed.
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    let mut drawn = BTreeMap::new();
    while drawn.len() < 15 {
        let (control, image) = next_draw(&mut ws, "fohDeck").await;
        drawn.insert(control, image);
    }
    assert_eq!(
        server.value("surface.fohDeck.connected").await,
        Some(json!(true))
    );
    assert_eq!(
        server.value("surface.fohDeck.current.main").await,
        Some(json!("cameras"))
    );
    assert_eq!(
        server.value("surface.fohDeck.model").await,
        Some(json!("virtual.deck15"))
    );
    let (label, image) = previewed(&server, &k0).await;
    assert_eq!(label, "1");
    assert_eq!(
        drawn["k0"], image,
        "the key is drawn as the preview draws it"
    );

    // Pressing k1 routes vh; k0 is redrawn with the new source.
    send(&mut ws, input("fohDeck", "k1", "down", 1000.0)).await;
    send(&mut ws, input("fohDeck", "k1", "up", 1080.0)).await;
    let (control, image) = next_draw(&mut ws, "fohDeck").await;
    assert_eq!(control, "k0");
    let (label, previewed_image) = previewed(&server, &k0).await;
    assert_eq!(label, "3");
    assert_eq!(image, previewed_image);

    // `why` on the route's state change walks back to the input's patch.
    let leaves = server
        .get(&format!(
            "/state?path={}",
            common::encode("vh.outputs[1].source")
        ))
        .await;
    let patch = leaves[0]["seq"].as_u64().unwrap();
    let chain = server.get(&format!("/journal/{patch}/why")).await;
    let kinds: Vec<&str> = chain
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds.first(), Some(&"state.patch"), "{kinds:?}");
    let tail = &kinds[kinds.len() - 3..];
    assert_eq!(
        tail,
        ["trigger.matched", "event", "state.patch"],
        "{kinds:?}"
    );
    let input = chain.as_array().unwrap().last().unwrap();
    assert_eq!(input["data"]["deviceTs"], json!(1000.0), "{input}");
    assert_eq!(
        input["data"]["ops"][0]["path"]["path"],
        json!(["fohDeck", "controls", "k1", "pressed"]),
        "{input}"
    );

    // State k0 doesn't read redraws only the key that reads it.
    let (status, body) = server
        .post(
            "/actions",
            json!({ "action": "vh2.route", "params": { "output": 1, "input": 5 } }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (control, _) = next_draw(&mut ws, "fohDeck").await;
    assert_eq!(control, "k2", "vh2 changed, so k0 isn't redrawn");

    // Editing a binding while shown redraws its key before the API answers.
    let mut edited = k0.clone();
    edited["props"]["background"] = json!({ "expr": "'#0000ff'" });
    let (status, body) = server.try_bind(id(&component), edited).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (control, _) = next_draw(&mut ws, "fohDeck").await;
    assert_eq!(control, "k0");

    // Switching to a page with nothing bound blanks the bound keys.
    let empty = create(&server, "/components", "component", deck_page("Empty")).await;
    let (status, body) = server
        .post(
            &format!("/surfaces/{}/current", id(&deck)),
            json!({ "component": id(&empty) }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut blanked = vec![
        next_draw(&mut ws, "fohDeck").await.0,
        next_draw(&mut ws, "fohDeck").await.0,
    ];
    blanked.sort();
    assert_eq!(blanked, ["k0", "k2"]);
    assert_eq!(
        server.value("surface.fohDeck.current.main").await,
        Some(json!("empty"))
    );

    // What the deck attached with, for "New page".
    let controls = server
        .get(&format!("/surfaces/{}/controls", id(&deck)))
        .await;
    assert_eq!(controls.as_array().unwrap().len(), 15);
    assert_eq!(controls[7]["at"], json!({ "x": 2, "y": 1 }));
    assert_eq!(controls[7]["inputs"], json!([{ "kind": "momentary" }]));

    // A page with keys the deck lacks doesn't fit.
    let wide = create(
        &server,
        "/components",
        "component",
        Server::page("Wide", json!(keys(16))),
    )
    .await;
    let (status, body) = server
        .post(
            &format!("/surfaces/{}/current", id(&deck)),
            json!({ "component": id(&wide) }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "doesNotFit");
    assert_eq!(body["controls"], json!(["k15"]));

    // Closing the socket detaches the surface.
    ws.close(None).await.unwrap();
    server
        .eventually(WAIT, "the surface to detach", || async {
            (server.value("surface.fohDeck.connected").await == Some(json!(false))).then_some(())
        })
        .await;

    server.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_surface_must_attach_as_itself() {
    let server = Server::start();
    let addr = server.listen().await;
    let component = create(&server, "/components", "component", deck_page("Cameras")).await;
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&component) }),
    )
    .await;

    // An unknown surface is refused before the upgrade.
    let refused = tokio_tungstenite::connect_async(format!("ws://{addr}/surface/nope")).await;
    assert!(refused.is_err());

    // Another surface's slug, input before attaching, overlapping keys.
    for (message, reason) in [
        (attach("other"), "not \"other\""),
        (
            input("fohDeck", "k0", "down", 1.0),
            "expected surface.attach",
        ),
        (json!({ "nope": 1 }), "bad notification"),
    ] {
        let mut ws = connect(&addr, id(&deck)).await;
        send(&mut ws, message).await;
        let (code, why) = closed(&mut ws).await;
        assert_eq!(code, CloseCode::Policy, "{why}");
        assert!(why.contains(reason), "{why:?} should say {reason:?}");
    }
    let mut bad = attach("fohDeck");
    bad["params"]["controls"][1]["at"] = json!({ "x": 0, "y": 0 });
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, bad).await;
    let (code, why) = closed(&mut ws).await;
    assert_eq!(code, CloseCode::Policy);
    assert!(why.starts_with("cannot attach"), "{why}");

    // A second attach replaces the first, whose socket is closed.
    let mut first = connect(&addr, id(&deck)).await;
    send(&mut first, attach("fohDeck")).await;
    for _ in 0..15 {
        next_draw(&mut first, "fohDeck").await;
    }
    let mut second = connect(&addr, id(&deck)).await;
    send(&mut second, attach("fohDeck")).await;
    let (code, why) = closed(&mut first).await;
    assert_eq!(
        (code, why.as_str()),
        (CloseCode::Normal, "attached elsewhere")
    );
    for _ in 0..15 {
        next_draw(&mut second, "fohDeck").await;
    }

    // Input with another slug closes the socket; deleting the surface too.
    send(&mut second, input("other", "k0", "down", 1.0)).await;
    let (code, _) = closed(&mut second).await;
    assert_eq!(code, CloseCode::Policy);
    let mut third = connect(&addr, id(&deck)).await;
    send(&mut third, attach("fohDeck")).await;
    for _ in 0..15 {
        next_draw(&mut third, "fohDeck").await;
    }
    assert_eq!(
        server.delete(&format!("/surfaces/{}", id(&deck))).await,
        StatusCode::NO_CONTENT
    );
    let (code, why) = closed(&mut third).await;
    assert_eq!((code, why.as_str()), (CloseCode::Normal, "surface deleted"));

    server.stop().await;
}

/// Starts a flow through its `api` trigger and waits for the run to end.
async fn run_flow(server: &Server, flow: &Value) -> Value {
    let (status, body) = server
        .post(&format!("/flows/{}/run", id(flow)), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let run = body["run"].as_str().unwrap().to_owned();
    server
        .eventually(WAIT, &format!("run {run} to finish"), || async {
            let info = server.get(&format!("/runs/{run}")).await;
            info.get("finished").is_some().then_some(info)
        })
        .await
}

/// core actions spec §2, §3: flows navigate the deck and press its keys
/// with the surface's own actions, on a fixed target and on one held in
/// `vars`, in simulate mode; run, cancel and disable another flow with its
/// own; and `core` has no actions left.
#[tokio::test(flavor = "multi_thread")]
async fn flows_drive_the_deck_and_other_flows_as_targets() {
    let server = Server::start();
    let addr = server.listen().await;
    // Rehearsal: device actions would be suppressed; core's are internal.
    server.app.core().set_simulate(true);

    let cams = create(&server, "/components", "component", deck_page("Cameras")).await;
    let audio = create(&server, "/components", "component", deck_page("Audio")).await;
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&cams) }),
    )
    .await;
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    server
        .eventually(WAIT, "the deck to attach", || async {
            (server.value("surface.fohDeck.current.main").await == Some(json!("cameras")))
                .then_some(())
        })
        .await;

    // A press on the audio component's k3 notes itself.
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Note audio press", "enabled": true, "concurrency": "parallel",
            "triggers": [{ "kind": "event", "from": { "component": id(&audio), "controls": "k3" }, "event": "press" }],
            "body": [{ "id": "note", "kind": "set", "path": "vars.audioPressed", "value": "trigger.control" }],
        }),
    )
    .await;
    let go = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Go to audio", "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [
                { "id": "pick", "kind": "set", "path": "vars.deck", "value": format!("'{}'", id(&deck)) },
                {
                    "id": "nav", "kind": "action",
                    "target": { "surface": { "ref": { "root": "vars", "path": ["deck"] } } },
                    "constraint": { "kind": "surface" },
                    "action": "navigate", "params": { "component": id(&audio) },
                },
                {
                    "id": "down", "kind": "action", "target": { "surface": id(&deck) },
                    "action": "inject", "params": { "control": "k3", "input": "down" },
                },
                {
                    "id": "up", "kind": "action", "target": { "surface": id(&deck) },
                    "action": "inject", "params": { "control": "k3", "input": "up" },
                },
            ],
        }),
    )
    .await;
    let info = run_flow(&server, &go).await;
    assert_eq!(info["status"], "ok", "{info}");
    assert_eq!(
        server.value("surface.fohDeck.current.main").await,
        Some(json!("audio"))
    );
    server
        .eventually(WAIT, "the injected press to run its flow", || async {
            (server.value("vars.audioPressed").await == Some(json!("k3"))).then_some(())
        })
        .await;

    // Each of the surface's actions is journaled requested → dispatched →
    // result, even in simulate mode, with the surface as its target.
    let journal = server.get("/journal?from=1&limit=2000").await;
    let entries = journal.as_array().unwrap();
    let kinds_of = |call: &str| -> Vec<&str> {
        entries
            .iter()
            .filter(|e| e["data"]["call"] == call)
            .map(|e| e["kind"].as_str().unwrap())
            .collect()
    };
    let requested: Vec<&Value> = entries
        .iter()
        .filter(|e| e["kind"] == "action.requested" && e["data"]["surface"] == id(&deck))
        .collect();
    assert_eq!(requested.len(), 3);
    for r in &requested {
        assert!(r["data"].get("conn").is_none(), "{r}");
        assert_eq!(
            kinds_of(r["data"]["call"].as_str().unwrap()),
            ["action.requested", "action.dispatched", "action.result"]
        );
    }
    // The injected press is the run's: its patch is caused by the request.
    let press = entries
        .iter()
        .rfind(|e| {
            e["kind"] == "event" && e["data"]["control"] == "k3" && e["data"]["event"] == "press"
        })
        .unwrap();
    assert_eq!(press["origin"]["step"], "down", "{press}");
    let chain = server
        .get(&format!("/journal/{}/why", press["seq"].as_u64().unwrap()))
        .await;
    let kinds: Vec<&str> = chain
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds[..3],
        ["event", "state.patch", "action.requested"],
        "{kinds:?}"
    );

    // A flow cancels another's runs and disables it.
    let victim = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Long", "enabled": true, "concurrency": "parallel",
            "triggers": [{ "kind": "api" }],
            "body": [{ "id": "pause", "kind": "wait", "for": "1h" }],
        }),
    )
    .await;
    let (_, started) = server
        .post(&format!("/flows/{}/run", id(&victim)), json!({}))
        .await;
    let victim_run = started["run"].as_str().unwrap().to_owned();
    let stopper = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Stop it", "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [
                { "id": "cancel", "kind": "action", "target": { "flow": id(&victim) }, "action": "cancelRuns" },
                { "id": "off", "kind": "action", "target": { "flow": id(&victim) }, "action": "setEnabled", "params": { "enabled": false } },
            ],
        }),
    )
    .await;
    let info = run_flow(&server, &stopper).await;
    assert_eq!(info["status"], "ok", "{info}");
    let victim_info = server.get(&format!("/runs/{victim_run}")).await;
    assert_eq!(victim_info["status"], "cancelled", "{victim_info}");
    let stored = server.get(&format!("/flows/{}", id(&victim))).await;
    assert_eq!(stored["enabled"], false, "{stored}");

    // `run` starts a flow through its call trigger and answers at once.
    let callee = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Callee", "enabled": true, "concurrency": "parallel",
            "triggers": [{ "kind": "call" }],
            "inputs": { "who": { "type": "string" } },
            "body": [{ "id": "note", "kind": "set", "path": "vars.called", "value": "input.who" }],
        }),
    )
    .await;
    let caller = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Caller", "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [{
                "id": "go", "kind": "action", "target": { "flow": id(&callee) },
                "action": "run", "params": { "inputs": { "who": "caller" } },
            }],
        }),
    )
    .await;
    let info = run_flow(&server, &caller).await;
    assert_eq!(info["status"], "ok", "{info}");
    let journal = server.get("/journal?from=1&limit=2000").await;
    let ran = journal
        .as_array()
        .unwrap()
        .iter()
        .rfind(|e| e["kind"] == "action.result")
        .unwrap();
    assert!(ran["data"]["result"]["run"].is_string(), "{ran}");
    server
        .eventually(WAIT, "the callee's run", || async {
            (server.value("vars.called").await == Some(json!("caller"))).then_some(())
        })
        .await;

    // A surface's brightness reaches the device, so a rehearsal suppresses it.
    let dim = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Dim", "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [{
                "id": "dim", "kind": "action", "target": { "surface": id(&deck) },
                "action": "setBrightness", "params": { "level": 0.5 },
            }],
        }),
    )
    .await;
    let info = run_flow(&server, &dim).await;
    assert_eq!(info["status"], "failed", "{info}");
    assert_eq!(info["error"]["code"], "suppressed", "{info}");

    // On save: a surface that doesn't exist, an action a surface doesn't
    // have, and `core`, which has no actions now.
    for (target, action, params, at, code) in [
        (
            json!({ "surface": "nope" }),
            "navigate",
            json!({ "component": null }),
            json!(["body", 0, "target", "surface"]),
            "unknownTarget",
        ),
        (
            json!({ "surface": id(&deck) }),
            "scroll",
            json!({}),
            json!(["body", 0, "action"]),
            "unknownAction",
        ),
        (
            json!({ "conn": "core" }),
            "navigate",
            json!({ "surface": id(&deck), "component": null }),
            json!(["body", 0, "action"]),
            "unknownAction",
        ),
    ] {
        let (status, body) = server
            .post(
                "/flows",
                json!({
                    "name": "Bad", "enabled": true, "concurrency": "ignore",
                    "triggers": [{ "kind": "api" }],
                    "body": [{ "id": "nav", "kind": "action", "target": target, "action": action, "params": params }],
                }),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(codes(&body), [(at, code.to_owned())], "{body}");
    }
    server.stop().await;
}

/// surfaces spec §11.4: a surface-scoped helper gets a cell on a surface the first time
/// it shows the helper's component, moves with the surface's slug, and goes when
/// the surface is deleted.
#[tokio::test(flavor = "multi_thread")]
async fn surface_scoped_helpers_live_on_the_surfaces_that_showed_their_component() {
    let server = Server::start();
    let cams = create(&server, "/components", "component", deck_page("Cams")).await;
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "Deck", "model": "virtual.deck15" }),
    )
    .await;
    server
        .bind(
            id(&cams),
            json!({
                "control": "k3",
                "helpers": { "latched": { "value": { "use": "toggle" }, "scope": "surface" } },
            }),
        )
        .await;
    let latched = |slug: &str| format!("surface.{slug}.controls.k3.helpers.latched");
    assert_eq!(server.value(&latched("deck")).await, None);

    let (status, body) = server
        .post(
            &format!("/surfaces/{}/current", id(&deck)),
            json!({ "component": id(&cams) }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    server
        .eventually(WAIT, "the helper's cell", || async {
            server
                .value(&latched("deck"))
                .await
                .filter(|v| *v == json!(false))
        })
        .await;

    let (status, body) = server
        .put(
            &format!("/surfaces/{}", id(&deck)),
            json!({ "name": "Desk", "slug": "desk", "model": "virtual.deck15" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    server
        .eventually(WAIT, "the helper under the new slug", || async {
            server
                .value(&latched("desk"))
                .await
                .filter(|v| *v == json!(false))
        })
        .await;
    assert_eq!(server.value(&latched("deck")).await, None);

    assert_eq!(
        server.delete(&format!("/surfaces/{}", id(&deck))).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(server.value(&latched("desk")).await, None);
    server.stop().await;
}

/// A flow a component owns (composition spec §2) handles its keys with the
/// component implied, keeps its status under the component, follows its
/// slug, and is deleted with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_component_owns_its_flows() {
    let server = Server::start();
    let addr = server.listen().await;
    let cams = create(&server, "/components", "component", deck_page("Cameras")).await;
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&cams) }),
    )
    .await;
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    server
        .eventually(WAIT, "the deck to attach", || async {
            (server.value("surface.fohDeck.current.main").await == Some(json!("cameras")))
                .then_some(())
        })
        .await;

    // `{controls}` without an owner names nothing.
    let note = json!({
        "name": "Note press", "enabled": true, "concurrency": "parallel",
        "triggers": [{ "kind": "event", "from": { "controls": "k3" }, "event": "press" }],
        "body": [{ "id": "note", "kind": "set", "path": "vars.pressed", "value": "trigger.control" }],
    });
    let (status, body) = server.post("/flows", note.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(codes(&body)[0].1, "notInScope");

    let mut owned = note;
    owned["owner"] = json!(id(&cams));
    let flow = create(&server, "/flows", "flow", owned).await;
    server
        .eventually(WAIT, "its status under the component", || async {
            server
                .value("component.cameras.flows.notePress.running")
                .await
        })
        .await;
    assert_eq!(server.value("flow.notePress.running").await, None);

    let press = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Press k3", "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [
                {
                    "id": "down", "kind": "action", "target": { "surface": id(&deck) },
                    "action": "inject", "params": { "control": "k3", "input": "down" },
                },
                {
                    "id": "up", "kind": "action", "target": { "surface": id(&deck) },
                    "action": "inject", "params": { "control": "k3", "input": "up" },
                },
            ],
        }),
    )
    .await;
    run_flow(&server, &press).await;
    server
        .eventually(WAIT, "the press to run the owned flow", || async {
            (server.value("vars.pressed").await == Some(json!("k3"))).then_some(())
        })
        .await;

    // Renaming the component moves the flow's home.
    let mut renamed = cams.clone();
    renamed["slug"] = json!("cams");
    let (status, body) = server
        .put(&format!("/components/{}", id(&cams)), renamed)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    server
        .eventually(WAIT, "its new home", || async {
            server.value("component.cams.flows.notePress.running").await
        })
        .await;
    assert_eq!(
        server
            .value("component.cameras.flows.notePress.running")
            .await,
        None
    );

    // Deleting the component deletes the flow.
    assert_eq!(
        server.delete(&format!("/components/{}", id(&cams))).await,
        StatusCode::NO_CONTENT
    );
    let (status, _) = server
        .call(Method::GET, &format!("/flows/{}", id(&flow)), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        server.value("component.cams.flows.notePress.running").await,
        None
    );

    // A component and its flow can be made together, the flow first.
    let component_id = "01JC0000000000000000000ABC";
    let (status, body) = server
        .post(
            "/batch",
            json!({ "ops": [
                { "op": "create", "type": "flow", "body": {
                    "name": "Owned", "enabled": true, "concurrency": "ignore", "owner": component_id,
                    "triggers": [{ "kind": "event", "from": { "controls": "k0" }, "event": "press" }],
                    "body": [],
                } },
                { "op": "create", "type": "component", "body": {
                    "id": component_id, "name": "Audio", "controls": keys(15), "show": {},
                } },
            ] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    server
        .eventually(WAIT, "the batch's flow under its component", || async {
            server.value("component.audio.flows.owned.running").await
        })
        .await;
}

/// plugin protocol spec §13.9, flows spec §2.1: a component template
/// constrains a target that follows state to its instances, as a custom
/// connection template does; the step is typed against a component's
/// actions on save, and when it runs anything else is `no_target`.
#[tokio::test(flavor = "multi_thread")]
async fn a_component_template_constrains_a_target_to_its_instances() {
    let server = Server::start();
    let template = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Camera page", "controls": keys(15),
            "params": { "camera": { "type": "string", "required": true } },
        }),
    )
    .await;
    let cam_b = create(
        &server,
        "/components",
        "component",
        json!({ "name": "Cam B", "template": id(&template), "params": { "camera": "Cam B" }, "show": {} }),
    )
    .await;
    let other = create(&server, "/components", "component", deck_page("Audio")).await;
    let step = |target: Value, constraint: Value, action: &str| {
        json!({
            "name": "Scroll it", "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [{
                "id": "s", "kind": "action", "target": target, "constraint": constraint,
                "action": action, "params": { "child": "isos", "by": 1 },
            }],
        })
    };
    let page = json!({ "ref": { "root": "vars", "path": ["page"] } });
    let by_template = json!({ "template": id(&template) });

    // Typed against a component's actions, and the constraint must fit.
    for (body, at, code) in [
        (
            step(
                json!({ "component": page }),
                by_template.clone(),
                "navigate",
            ),
            json!(["body", 0, "action"]),
            "unknownAction",
        ),
        (
            step(json!({ "surface": page }), by_template.clone(), "scroll"),
            json!(["body", 0, "constraint"]),
            "invalid",
        ),
        (
            step(
                json!({ "component": page }),
                json!({ "template": "nope" }),
                "scroll",
            ),
            json!(["body", 0, "constraint", "template"]),
            "unknownTarget",
        ),
        (
            step(json!({ "component": "nope" }), json!(null), "scroll"),
            json!(["body", 0, "target", "component"]),
            "unknownTarget",
        ),
    ] {
        let mut body = body;
        if body["body"][0]["constraint"].is_null() {
            body["body"][0]
                .as_object_mut()
                .unwrap()
                .remove("constraint");
        }
        let (status, saved) = server.post("/flows", body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {saved}");
        assert_eq!(codes(&saved), [(at, code.to_owned())], "{body}: {saved}");
    }
    let flow = create(
        &server,
        "/flows",
        "flow",
        step(json!({ "component": page }), by_template, "scroll"),
    )
    .await;

    // An instance gets the action, which has no list to scroll; the
    // template itself and another component are no target.
    let set_page = |page: String| {
        let server = &server;
        async move {
            let set = create(
                server,
                "/flows",
                "flow",
                json!({
                    "name": format!("Pick {page}"), "enabled": true, "concurrency": "ignore",
                    "triggers": [{ "kind": "api" }],
                    "body": [{ "id": "s", "kind": "set", "path": "vars.page", "value": format!("'{page}'") }],
                }),
            )
            .await;
            assert_eq!(run_flow(server, &set).await["status"], "ok");
        }
    };
    for (page, code) in [
        (id(&cam_b), "unknownChild"),
        (id(&template), "no_target"),
        (id(&other), "no_target"),
    ] {
        set_page(page.to_owned()).await;
        let info = run_flow(&server, &flow).await;
        assert_eq!(info["status"], "failed", "{page}: {info}");
        assert_eq!(info["error"]["code"], code, "{page}: {info}");
    }
    server.stop().await;
}

/// composition spec §1, §7.3: a component template with a `camera` param,
/// shown through an instance that binds it. The instance is stored as its
/// identity, params and `show`; its keys draw the template's bindings with
/// its params, a fix to the template reaches it, and a change it can't
/// satisfy is refused, naming it.
#[tokio::test(flavor = "multi_thread")]
async fn a_component_template_is_shown_through_its_instances() {
    let server = Server::start();
    let addr = server.listen().await;
    let page = |label: Value| {
        json!({
            "name": "Camera page", "controls": keys(15),
            "params": { "camera": { "type": "string", "required": true } },
            "bindings": [{ "id": "name", "control": "k0", "props": { "label": label } }],
        })
    };
    let camera = json!({ "ref": { "scope": "params", "path": ["camera"] } });

    // A template's refs name its own params, and one that's only shown
    // through instances isn't shown itself.
    let mut wrong = page(json!({ "ref": { "scope": "params", "path": ["cam"] } }));
    wrong["show"] = json!({});
    let (status, body) = server.post("/components", wrong).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        codes(&body),
        [
            (json!(["show"]), "unboundParam".into()),
            (
                json!(["bindings", 0, "props", "label", "ref"]),
                "unknownParam".into()
            ),
        ]
    );
    let template = create(&server, "/components", "component", page(camera.clone())).await;

    // An instance has its identity, its template, its params and `show`.
    let instance = |name: &str, params: Value| json!({ "name": name, "template": id(&template), "params": params, "show": {} });
    for (body, code) in [
        (instance("Cam B", json!({ "cam": "Cam B" })), "unknownParam"),
        (instance("Cam B", json!({})), "badInstance"),
        (
            json!({ "name": "Cam B", "template": id(&template), "params": { "camera": "Cam B" } }),
            "invalid",
        ),
        (
            json!({ "name": "Cam B", "template": "nope", "show": {} }),
            "unknownTemplate",
        ),
    ] {
        let (status, saved) = server.post("/components", body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {saved}");
        assert_eq!(codes(&saved)[0].1, code, "{body}: {saved}");
    }
    let mut with_controls = instance("Cam B", json!({ "camera": "Cam B" }));
    with_controls["controls"] = json!(keys(1));
    let (status, _) = server.post("/components", with_controls).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let cam_b = create(
        &server,
        "/components",
        "component",
        instance("Cam B", json!({ "camera": "Cam B" })),
    )
    .await;
    assert_eq!(
        cam_b,
        json!({
            "id": id(&cam_b), "name": "Cam B", "slug": "camB",
            "template": id(&template), "params": { "camera": "Cam B" }, "show": {},
        }),
        "stored as an instance, with no body of its own"
    );
    let (status, body) = server
        .post(
            "/components",
            json!({ "name": "Again", "template": id(&cam_b), "params": { "camera": "x" }, "show": {} }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(codes(&body)[0].1, "templateIsInstance");

    // Shown, it draws the template's binding with its own params.
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&cam_b) }),
    )
    .await;
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    let mut drawn = BTreeMap::new();
    while drawn.len() < 15 {
        let (control, image) = next_draw(&mut ws, "fohDeck").await;
        drawn.insert(control, image);
    }
    assert_eq!(
        server.value("component.camB.params.camera").await,
        Some(json!("Cam B"))
    );
    let (_, image) = previewed(
        &server,
        &json!({ "control": "k0", "props": { "label": "Cam B" } }),
    )
    .await;
    assert_eq!(
        drawn["k0"], image,
        "k0 is labelled with the instance's camera"
    );

    // A fix to the template reaches the instance.
    let (status, body) = edit(&server, id(&template), |t| {
        t["bindings"][0]["props"]["label"] =
            json!({ "use": "template", "parts": ["Cam: ", camera.clone()] });
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (control, image) = next_draw(&mut ws, "fohDeck").await;
    assert_eq!(control, "k0");
    let (_, expected) = previewed(
        &server,
        &json!({ "control": "k0", "props": { "label": "Cam: Cam B" } }),
    )
    .await;
    assert_eq!(image, expected);

    // A change the instance can't satisfy is refused, naming it.
    let (status, body) = edit(&server, id(&template), |t| {
        t["params"]["iso"] = json!({ "type": "number", "required": true });
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(codes(&body), [(json!(["params"]), "badInstance".into())]);
    let message = body["errors"][0]["message"].as_str().unwrap();
    assert!(message.contains("\"Cam B\""), "{message}");

    // A template with instances stays until they go.
    let template_uri = format!("/components/{}", id(&template));
    assert_eq!(server.delete(&template_uri).await, StatusCode::CONFLICT);
    assert_eq!(
        server.delete(&format!("/components/{}", id(&cam_b))).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(server.value("component.camB.params.camera").await, None);
    assert_eq!(server.delete(&template_uri).await, StatusCode::NO_CONTENT);
}

/// composition spec §1: instances survive a restart with their templates'
/// bodies.
#[tokio::test(flavor = "multi_thread")]
async fn component_instances_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let start = || {
        Server::with_app(
            App::start(Config {
                data_dir: dir.path().to_owned(),
                root: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
                plugins: Config::default_plugins(),
                deno: "deno".into(),
                devices: Default::default(),
            })
            .unwrap(),
        )
    };
    let server = start();
    let key = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Tally key", "controls": [{ "id": "key", "inputs": ["momentary"], "outputs": ["image"] }],
            "params": { "camera": { "type": "string", "required": true } },
            "bindings": [{
                "id": "look", "control": "key",
                "props": { "label": { "ref": { "scope": "params", "path": ["camera"] } } },
                "helpers": { "latched": { "value": { "use": "toggle" } } },
            }],
        }),
    )
    .await;
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Pick", "enabled": true, "concurrency": "parallel", "owner": id(&key),
            "triggers": [{ "kind": "event", "from": { "controls": "key" }, "event": "press" }],
            "body": [{ "id": "pick", "kind": "set", "path": "vars.selected", "value": "params.camera" }],
        }),
    )
    .await;
    let template = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Camera page", "controls": keys(15),
            "params": { "camera": { "type": "string", "default": "Cam A" } },
            "bindings": [{
                "id": "name", "control": "k0",
                "props": { "label": { "ref": { "scope": "params", "path": ["camera"] } } },
            }],
            "children": { "tally": {
                "template": id(&key),
                "params": { "camera": { "ref": { "scope": "params", "path": ["camera"] } } },
                "controls": { "key": "k1" },
            } },
        }),
    )
    .await;
    create(
        &server,
        "/components",
        "component",
        json!({ "name": "Cam C", "template": id(&template), "params": { "camera": "Cam C" }, "show": {} }),
    )
    .await;
    drop(server);

    let server = start();
    server
        .eventually(WAIT, "the instance's param", || async {
            (server.value("component.camC.params.camera").await == Some(json!("Cam C")))
                .then_some(())
        })
        .await;
    // Its child comes back with it (composition spec §8).
    for path in [
        "component.camC.parts.tally.params.camera",
        "component.camC.parts.tally.controls.key.latched",
        "component.camC.parts.tally.flows.pick.running",
    ] {
        server.eventually(WAIT, path, || server.value(path)).await;
    }
    assert_eq!(
        server
            .value("component.camC.parts.tally.params.camera")
            .await,
        Some(json!("Cam C"))
    );
    let problems = server.get("/components/problems").await;
    assert_eq!(problems, json!([]), "its binding evaluates: {problems}");
}

/// composition spec §2, §7.2: a flow owned by a component template runs
/// once per instance, with that instance's params, on that instance's
/// controls. A free-standing flow on the template's key gets the instance
/// and the component in `trigger`, and no params.
#[tokio::test(flavor = "multi_thread")]
async fn a_templates_owned_flow_runs_per_instance() {
    let server = Server::start();
    let addr = server.listen().await;
    let template = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Camera control", "controls": keys(15),
            "params": { "camera": { "type": "string", "required": true } },
        }),
    )
    .await;
    let instance = |name: &str| json!({ "name": name, "template": id(&template), "params": { "camera": name }, "show": {} });
    let cam_a = create(&server, "/components", "component", instance("Cam A")).await;
    let cam_b = create(&server, "/components", "component", instance("Cam B")).await;

    let pick = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Pick", "enabled": true, "concurrency": "parallel", "owner": id(&template),
            "triggers": [{ "kind": "event", "from": { "controls": "k3" }, "event": "press" }],
            "body": [{ "id": "pick", "kind": "set", "path": "vars.selected", "value": "params.camera" }],
        }),
    )
    .await;
    for slug in ["camA", "camB"] {
        let path = format!("component.{slug}.flows.pick.running");
        server.eventually(WAIT, &path, || server.value(&path)).await;
    }
    assert_eq!(
        server
            .value("component.cameraControl.flows.pick.running")
            .await,
        None,
        "an abstract template only runs through its instances"
    );
    let (status, body) = server
        .post(
            "/flows",
            json!({
                "name": "Bad", "enabled": true, "concurrency": "parallel", "owner": id(&cam_a),
                "triggers": [{ "kind": "event", "from": { "controls": "k3" }, "event": "press" }],
                "body": [],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(codes(&body)[0].0, json!(["owner"]));

    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Note", "enabled": true, "concurrency": "parallel",
            "triggers": [{ "kind": "event", "from": { "component": id(&template), "controls": "k3" }, "event": "press" }],
            "body": [{
                "id": "note", "kind": "set", "path": "vars.seen",
                "value": "[trigger.component, trigger.instance[0].instance, trigger.instance[0].template, params.camera === undefined]",
            }],
        }),
    )
    .await;

    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&cam_a) }),
    )
    .await;
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    server
        .eventually(WAIT, "the deck to attach", || async {
            (server.value("surface.fohDeck.current.main").await == Some(json!("camA")))
                .then_some(())
        })
        .await;
    let press = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Press k3", "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [
                {
                    "id": "down", "kind": "action", "target": { "surface": id(&deck) },
                    "action": "inject", "params": { "control": "k3", "input": "down" },
                },
                {
                    "id": "up", "kind": "action", "target": { "surface": id(&deck) },
                    "action": "inject", "params": { "control": "k3", "input": "up" },
                },
            ],
        }),
    )
    .await;

    run_flow(&server, &press).await;
    server
        .eventually(WAIT, "Cam A's press", || async {
            (server.value("vars.selected").await == Some(json!("Cam A"))).then_some(())
        })
        .await;
    server
        .eventually(WAIT, "the free-standing flow", || async {
            server.value("vars.seen").await
        })
        .await;
    assert_eq!(
        server.value("vars.seen").await,
        Some(json!([id(&cam_a), id(&cam_a), id(&template), true]))
    );
    // The press and its run are journaled inside Cam A, named as they are now.
    let inside = server
        .get(&format!(
            "/journal?from=1&limit=1000&instance={}",
            id(&cam_a)
        ))
        .await;
    let inside = inside.as_array().unwrap();
    let press_event = inside
        .iter()
        .find(|e| {
            e["kind"] == "event" && e["data"]["control"] == "k3" && e["data"]["event"] == "press"
        })
        .unwrap_or_else(|| panic!("no press inside Cam A: {inside:?}"));
    assert_eq!(
        press_event["instance"],
        json!([{
            "template": id(&template), "instance": id(&cam_a),
            "name": "Cam A", "templateName": "Camera control",
        }])
    );
    assert!(
        inside.iter().any(|e| e["kind"] == "run.started"),
        "{inside:?}"
    );

    let (status, body) = server
        .post(
            &format!("/surfaces/{}/current", id(&deck)),
            json!({ "component": id(&cam_b) }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    run_flow(&server, &press).await;
    server
        .eventually(WAIT, "Cam B's press", || async {
            (server.value("vars.selected").await == Some(json!("Cam B"))).then_some(())
        })
        .await;

    // Each run is made inside the instance it ran for.
    let runs = |query: String| {
        let server = &server;
        async move {
            server
                .get(&format!("/runs?{query}"))
                .await
                .as_array()
                .unwrap()
                .len()
        }
    };
    server
        .eventually(WAIT, "both runs listed", || async {
            (runs(format!("template={}", id(&template))).await == 2).then_some(())
        })
        .await;
    assert_eq!(runs(format!("instance={}", id(&cam_b))).await, 1);

    // An instance that goes takes its runs of the flow with it.
    assert_eq!(
        server.delete(&format!("/components/{}", id(&cam_b))).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        server.value("component.camB.flows.pick.running").await,
        None
    );
    assert!(
        server
            .value("component.camA.flows.pick.running")
            .await
            .is_some()
    );
    let _ = pick;
}

/// composition spec §8: a page with two "Camera strip" children, each with
/// a "Tally key" child. Params pass down one binding at a time, helpers and
/// owned flows live under each child's home, a press is made inside the
/// chain of children it's in, and saving checks fit, coverage and recursion.
#[tokio::test(flavor = "multi_thread")]
async fn children_nest_and_pass_their_params_down() {
    let server = Server::start();
    let addr = server.listen().await;
    let key = json!([{ "id": "key", "inputs": ["momentary"], "outputs": ["image"] }]);
    let tally = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Tally key", "controls": key,
            "params": {
                "camera": { "type": "string", "required": true },
                "label": { "type": "string", "default": "?" },
            },
            "bindings": [{
                "id": "look", "control": "key",
                "props": { "label": { "ref": { "scope": "params", "path": ["label"] } } },
                "helpers": { "latched": { "value": { "use": "toggle" } } },
            }],
        }),
    )
    .await;
    let strip = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Camera strip",
            "controls": [
                { "id": "tally", "inputs": ["momentary"], "outputs": ["image"] },
                { "id": "rec", "inputs": ["momentary"], "outputs": ["image"] },
            ],
            "params": { "camera": { "type": "string", "required": true } },
            "children": { "tally": {
                "template": id(&tally),
                "params": {
                    "camera": { "ref": { "scope": "params", "path": ["camera"] } },
                    "label": { "expr": "params.camera + ' tally'" },
                },
                "controls": { "key": "tally" },
            } },
            "bindings": [{ "id": "rec", "control": "rec", "props": { "label": "REC" } }],
        }),
    )
    .await;
    let child = |camera: &str, tally: &str, rec: &str| json!({ "template": id(&strip), "params": { "camera": camera }, "controls": { "tally": tally, "rec": rec } });
    let page = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Cameras", "controls": keys(15), "show": {},
            "children": { "camA": child("Cam A", "k0", "k5"), "camB": child("Cam B", "k1", "k6") },
        }),
    )
    .await;
    // Stored as written: children aren't expanded on the wire.
    assert_eq!(page["children"]["camB"], child("Cam B", "k1", "k6"));
    assert!(page.get("parts").is_none());

    // Each child's params are cells under its home, read from its container's.
    let tally_b = "component.cameras.parts.camB.parts.tally";
    let label = format!("{tally_b}.params.label");
    server
        .eventually(WAIT, &label, || async {
            (server.value(&label).await == Some(json!("Cam B tally"))).then_some(())
        })
        .await;
    assert_eq!(
        server
            .value("component.cameras.parts.camA.params.camera")
            .await,
        Some(json!("Cam A"))
    );
    let problems = server.get("/components/problems").await;
    assert_eq!(
        problems,
        json!([]),
        "the children's bindings evaluate: {problems}"
    );

    // One flow owned by the key's template runs for each key.
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Pick", "enabled": true, "concurrency": "parallel", "owner": id(&tally),
            "triggers": [{ "kind": "event", "from": { "controls": "key" }, "event": "press" }],
            "body": [{ "id": "pick", "kind": "set", "path": "vars.selected", "value": "params.camera" }],
        }),
    )
    .await;
    for path in [
        "component.cameras.parts.camA.parts.tally.flows.pick.running".to_owned(),
        format!("{tally_b}.flows.pick.running"),
    ] {
        server.eventually(WAIT, &path, || server.value(&path)).await;
    }
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Note", "enabled": true, "concurrency": "parallel",
            "triggers": [{ "kind": "event", "from": { "component": id(&tally) }, "event": "press" }],
            "body": [{
                "id": "note", "kind": "set", "path": "vars.seen",
                "value": "[trigger.component, trigger.control, trigger.instance.map(l => l.instance)]",
            }],
        }),
    )
    .await;

    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&page) }),
    )
    .await;
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    server
        .eventually(WAIT, "the deck to attach", || async {
            (server.value("surface.fohDeck.current.main").await == Some(json!("cameras")))
                .then_some(())
        })
        .await;
    send(&mut ws, input("fohDeck", "k1", "down", 1.0)).await;
    send(&mut ws, input("fohDeck", "k1", "up", 1.1)).await;
    server
        .eventually(WAIT, "Cam B's tally key", || async {
            (server.value("vars.selected").await == Some(json!("Cam B"))).then_some(())
        })
        .await;
    let strip_b = format!("{}/camB", id(&page));
    let tally_b_id = format!("{strip_b}/tally");
    server
        .eventually(WAIT, "the free-standing flow", || async {
            server.value("vars.seen").await
        })
        .await;
    assert_eq!(
        server.value("vars.seen").await,
        Some(json!([id(&page), "k1", [strip_b, tally_b_id]]))
    );
    let latched = format!("{tally_b}.controls.key.latched");
    server
        .eventually(WAIT, &latched, || async {
            (server.value(&latched).await == Some(json!(true))).then_some(())
        })
        .await;

    // The press is journaled inside the strip and its key, named by slug.
    let inside = server
        .get(&format!("/journal?from=1&limit=1000&instance={tally_b_id}"))
        .await;
    let press = inside
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "event" && e["data"]["event"] == "press")
        .unwrap_or_else(|| panic!("no press inside Cam B's key: {inside}"));
    assert_eq!(
        press["instance"],
        json!([
            { "template": id(&strip), "instance": strip_b, "name": "camB", "templateName": "Camera strip" },
            { "template": id(&tally), "instance": tally_b_id, "name": "tally", "templateName": "Tally key" },
        ])
    );

    // Saving checks where children are placed.
    let (status, body) = edit(&server, id(&page), |c| {
        c["children"]["camC"] = json!({ "template": id(&strip), "params": { "camera": "Cam C" }, "controls": { "tally": "k1" } });
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        codes(&body),
        [
            (
                json!(["children", "camC", "controls"]),
                "unmappedControl".into()
            ),
            (
                json!(["children", "camC", "controls", "tally"]),
                "duplicateControl".into()
            ),
        ]
    );
    let (status, body) = server
        .post(
            "/components",
            json!({
                "name": "Dial", "controls": [{ "id": "d", "inputs": ["relative"] }],
                "children": { "t": { "template": id(&tally), "params": { "camera": "x" }, "controls": { "key": "d" } } },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        codes(&body),
        [(
            json!(["children", "t", "controls", "key"]),
            "doesNotFit".into()
        )]
    );
    let (status, body) = edit(&server, id(&tally), |c| {
        c["controls"] = json!([
            { "id": "key", "inputs": ["momentary"], "outputs": ["image"] },
            { "id": "led", "outputs": ["image"] },
        ]);
        c["children"] = json!({ "s": { "template": id(&strip), "params": { "camera": "x" }, "controls": { "tally": "led", "rec": "key" } } });
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let found = codes(&body);
    assert!(
        found.contains(&(json!(["children"]), "recursiveTemplate".into())),
        "{found:?}"
    );

    // A change a child can't satisfy names it, and a used template stays.
    let (status, body) = edit(&server, id(&tally), |c| {
        c["params"]["input"] = json!({ "type": "number", "required": true });
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(codes(&body), [(json!(["params"]), "badInstance".into())]);
    assert!(
        body.to_string().contains("tally, in Camera strip"),
        "{body}"
    );
    assert_eq!(
        server.delete(&format!("/components/{}", id(&tally))).await,
        StatusCode::CONFLICT
    );

    // A fix to the key reaches every use, two levels down.
    let (status, body) = edit(&server, id(&tally), |c| {
        c["bindings"][0]["props"]["label"] = json!({ "expr": "'[' + params.label + ']'" });
        c["bindings"][0]["helpers"]["armed"] = json!({ "value": { "use": "toggle" } });
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for strip in ["camA", "camB"] {
        let armed = format!("component.cameras.parts.{strip}.parts.tally.controls.key.armed");
        server
            .eventually(WAIT, &armed, || server.value(&armed))
            .await;
    }
    // The re-expanded bindings settle without problems.
    server
        .eventually(WAIT, "no problems", || async {
            (server.get("/components/problems").await == json!([])).then_some(())
        })
        .await;
}

/// composition spec §1.2: a "Camera strip" whose record key is a param of
/// kind `component`. Three strips on a page, one with a different record
/// key: each strip is made of the component its param holds, a fix to the
/// strip reaches all three, and what's chosen is checked where it's used.
#[tokio::test(flavor = "multi_thread")]
async fn a_param_holds_the_component_a_child_is_made_of() {
    let server = Server::start();
    let key = json!([{ "id": "key", "inputs": ["momentary"], "outputs": ["image"] }]);
    let record_key = |name: &str, helper: &str| {
        json!({
            "name": name, "controls": key,
            "params": { "camera": { "type": "string", "required": true } },
            "bindings": [{
                "id": "look", "control": "key",
                "props": { "label": { "ref": { "scope": "params", "path": ["camera"] } } },
                "helpers": { helper: { "value": { "use": "toggle" } } },
            }],
        })
    };
    let plain = create(
        &server,
        "/components",
        "component",
        record_key("Record key", "rec"),
    )
    .await;
    let special = create(
        &server,
        "/components",
        "component",
        record_key("Special record key", "special"),
    )
    .await;
    let strip = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Camera strip",
            "controls": [
                { "id": "tally", "inputs": ["momentary"], "outputs": ["image"] },
                { "id": "rec", "inputs": ["momentary"], "outputs": ["image"] },
            ],
            "params": {
                "camera": { "type": "string", "required": true },
                "recordKey": { "kind": "component", "default": id(&plain) },
            },
            "children": { "rec": {
                "template": { "param": "recordKey" },
                "params": { "camera": { "ref": { "scope": "params", "path": ["camera"] } } },
                "controls": { "key": "rec" },
            } },
            "bindings": [{ "id": "tally", "control": "tally", "props": { "label": "T" } }],
        }),
    )
    .await;
    assert_eq!(
        strip["children"]["rec"]["template"],
        json!({ "param": "recordKey" })
    );
    let child = |camera: &str, tally: &str, rec: &str| json!({ "template": id(&strip), "params": { "camera": camera }, "controls": { "tally": tally, "rec": rec } });
    let mut cam_c = child("Cam C", "k2", "k7");
    cam_c["params"]["recordKey"] = json!(id(&special));
    let page = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Cameras", "controls": keys(15), "show": {},
            "children": { "camA": child("Cam A", "k0", "k5"), "camB": child("Cam B", "k1", "k6"), "camC": cam_c },
        }),
    )
    .await;

    // Cam C's record key is the special one; the others' are the default.
    let rec = |cam: &str, helper: &str| {
        format!("component.cameras.parts.{cam}.parts.rec.controls.key.{helper}")
    };
    for (cam, helper) in [("camA", "rec"), ("camB", "rec"), ("camC", "special")] {
        let path = rec(cam, helper);
        server.eventually(WAIT, &path, || server.value(&path)).await;
    }
    assert_eq!(server.value(&rec("camC", "rec")).await, None);
    assert_eq!(
        server
            .value("component.cameras.parts.camC.parts.rec.params.camera")
            .await,
        Some(json!("Cam C"))
    );
    let problems = server.get("/components/problems").await;
    assert_eq!(problems, json!([]), "{problems}");

    // A fix to the strip reaches all three.
    let (status, body) = edit(&server, id(&strip), |c| {
        c["bindings"][0]["helpers"] = json!({ "armed": { "value": { "use": "toggle" } } });
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for cam in ["camA", "camB", "camC"] {
        let armed = format!("component.cameras.parts.{cam}.controls.tally.armed");
        server
            .eventually(WAIT, &armed, || server.value(&armed))
            .await;
    }

    // A record key whose controls don't fit is refused, and the binding is an ID.
    let dial = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Dial", "controls": [{ "id": "key", "inputs": ["relative"] }],
            "params": { "camera": { "type": "string" } },
        }),
    )
    .await;
    let (status, body) = edit(&server, id(&page), |c| {
        c["children"]["camB"]["params"]["recordKey"] = json!(id(&dial));
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        codes(&body),
        [(
            json!(["children", "camB", "params", "recordKey"]),
            "badInstance".into()
        )]
    );
    assert!(
        body.to_string()
            .contains("\\\"Dial\\\" doesn't fit child \\\"rec\\\""),
        "{body}"
    );
    let (status, body) = edit(&server, id(&page), |c| {
        c["children"]["camB"]["params"]["recordKey"] =
            json!({ "ref": { "root": "vars", "path": ["key"] } });
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        codes(&body),
        [(
            json!(["children", "camB", "params", "recordKey"]),
            "templateNotLiteral".into()
        )]
    );

    // A change to the chosen component that no longer fits names its use,
    // and a chosen component stays.
    let (status, body) = edit(&server, id(&special), |c| {
        c["controls"][0]["inputs"] = json!(["relative"]);
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(codes(&body), [(json!(["params"]), "badInstance".into())]);
    assert!(body.to_string().contains("camC, in Cameras"), "{body}");
    assert_eq!(
        server
            .delete(&format!("/components/{}", id(&special)))
            .await,
        StatusCode::CONFLICT
    );

    // A strip can't hold itself through its param.
    let (status, body) = edit(&server, id(&strip), |c| {
        c["params"]["recordKey"]["default"] = json!(id(&strip));
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let found = codes(&body);
    assert!(
        found.contains(&(json!(["children"]), "recursiveTemplate".into())),
        "{found:?}"
    );
}

/// Sets `vars.cams` through a flow.
async fn set_cams(server: &Server, cams: &[&str]) {
    let flow = create(
        server,
        "/flows",
        "flow",
        json!({
            "name": format!("Cams {}", cams.len()), "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [{ "id": "s", "kind": "set", "path": "vars.cams", "value": json!(cams).to_string() }],
        }),
    )
    .await;
    let info = run_flow(server, &flow).await;
    assert_eq!(info["status"], "ok", "{info}");
}

/// Presses a key of the deck, and waits for its flow to note the camera.
async fn press_for(server: &Server, ws: &mut Socket, control: &str, camera: &str, ts: f64) {
    send(ws, input("fohDeck", control, "down", ts)).await;
    send(ws, input("fohDeck", control, "up", ts + 0.1)).await;
    server
        .eventually(WAIT, &format!("{control} to pick {camera}"), || async {
            (server.value("vars.selected").await == Some(json!(camera))).then_some(())
        })
        .await;
}

/// composition spec §8.2: a "Tally key" child with `forEach` over a live
/// list of cameras puts one key per camera on the next control of `over`,
/// scrolls when there are more cameras than keys, and a press carries the
/// item in `trigger`.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_with_for_each_puts_a_key_per_item() {
    let server = Server::start();
    let addr = server.listen().await;
    let tally = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Tally key",
            "controls": [{ "id": "key", "inputs": ["momentary"], "outputs": ["image"] }],
            "params": { "camera": { "type": "string", "required": true } },
            "bindings": [{
                "id": "look", "control": "key",
                "props": { "label": { "ref": { "scope": "params", "path": ["camera"] } } },
                "helpers": { "latched": { "value": { "use": "toggle" } } },
            }],
        }),
    )
    .await;
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Pick", "enabled": true, "concurrency": "parallel", "owner": id(&tally),
            "triggers": [{ "kind": "event", "from": { "controls": "key" }, "event": "press" }],
            "body": [{ "id": "pick", "kind": "set", "path": "vars.selected", "value": "params.camera" }],
        }),
    )
    .await;
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Note", "enabled": true, "concurrency": "parallel",
            "triggers": [{ "kind": "event", "from": { "component": id(&tally) }, "event": "press" }],
            "body": [{ "id": "note", "kind": "set", "path": "vars.seen", "value": "[trigger.item, trigger.index, trigger.key]" }],
        }),
    )
    .await;
    let page = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Cameras", "controls": keys(15), "show": {},
            "children": { "cams": {
                "template": id(&tally),
                "forEach": { "items": { "ref": { "root": "vars", "path": ["cams"] } } },
                "over": { "region": { "x": 0, "y": 0, "w": 3, "h": 1 } },
                "overflow": "scroll",
                "params": { "camera": { "expr": "item" } },
            } },
            "bindings": [{ "id": "back", "control": "k14", "props": { "label": "Back" } }],
        }),
    )
    .await;
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&page) }),
    )
    .await;
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    server
        .eventually(WAIT, "the deck to attach", || async {
            (server.value("surface.fohDeck.current.main").await == Some(json!("cameras")))
                .then_some(())
        })
        .await;

    // Two cameras: two keys, each an instance under the child's home.
    set_cams(&server, &["Cam A", "Cam B"]).await;
    let item =
        |cam: &str, rest: &str| format!("component.cameras.parts.cams.items[\"{cam}\"].{rest}");
    // An item's key helper is there while the deck shows it, which is when
    // a press on its key reaches it.
    let shown = |cam: &str, on: bool| {
        let latched = item(cam, "controls.key.latched");
        let server = &server;
        async move {
            let what = format!("{latched} to be shown: {on}");
            server
                .eventually(WAIT, &what, || async {
                    (server.value(&latched).await.is_some() == on).then_some(())
                })
                .await
        }
    };
    for cam in ["Cam A", "Cam B"] {
        let path = item(cam, "params.camera");
        server
            .eventually(WAIT, &path, || async {
                (server.value(&path).await == Some(json!(cam))).then_some(())
            })
            .await;
        shown(cam, true).await;
    }
    press_for(&server, &mut ws, "k1", "Cam B", 1.0).await;
    server
        .eventually(WAIT, "the press's item", || async {
            (server.value("vars.seen").await == Some(json!(["Cam B", 1, "Cam B"]))).then_some(())
        })
        .await;
    let problems = server.get("/components/problems").await;
    assert_eq!(problems, json!([]), "{problems}");

    // Five cameras on three keys: the list scrolls.
    set_cams(&server, &["Cam A", "Cam B", "Cam C", "Cam D", "Cam E"]).await;
    let e = item("Cam E", "params.camera");
    server.eventually(WAIT, &e, || server.value(&e)).await;
    shown("Cam C", true).await;
    press_for(&server, &mut ws, "k2", "Cam C", 2.0).await;
    let scroll = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Scroll", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [{
                "id": "s", "kind": "action", "target": { "component": id(&page) }, "action": "scroll",
                "params": { "child": "cams", "by": 5 },
            }],
        }),
    )
    .await;
    let info = run_flow(&server, &scroll).await;
    assert_eq!(info["status"], "ok", "{info}");
    assert_eq!(
        server.value("component.cameras.parts.cams.offset").await,
        Some(json!(2)),
        "kept within the items"
    );
    shown("Cam E", true).await;
    shown("Cam A", false).await;
    press_for(&server, &mut ws, "k2", "Cam E", 3.0).await;
    press_for(&server, &mut ws, "k0", "Cam C", 4.0).await;

    // Removing cameras ends their instances, journaled with the item.
    set_cams(&server, &["Cam A", "Cam B"]).await;
    server
        .eventually(WAIT, "Cam E to go", || async {
            server.value(&e).await.is_none().then_some(())
        })
        .await;
    shown("Cam A", true).await;
    press_for(&server, &mut ws, "k1", "Cam B", 5.0).await;
    let journal = server
        .get(&format!(
            "/journal?from=1&limit=2000&instance={}/cams",
            id(&page)
        ))
        .await;
    let kinds: Vec<(&str, &Value)> = journal
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"].as_str().unwrap().starts_with("instance."))
        .map(|e| (e["kind"].as_str().unwrap(), &e["instance"][0]["key"]))
        .collect();
    assert_eq!(
        kinds.iter().filter(|(k, _)| *k == "instance.added").count(),
        5,
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&("instance.removed", &json!("Cam E"))),
        "{kinds:?}"
    );

    // Saving checks the template, `over` and what it covers.
    let (status, body) = edit(&server, id(&page), |c| {
        c["bindings"][0]["control"] = json!("k1");
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        codes(&body),
        [(
            json!(["children", "cams", "over"]),
            "duplicateControl".into()
        )]
    );
    let (status, body) = edit(&server, id(&page), |c| {
        c["children"]["cams"]
            .as_object_mut()
            .unwrap()
            .remove("over");
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        codes(&body),
        [(json!(["children", "cams", "over"]), "invalid".into())]
    );
    let (status, body) = edit(&server, id(&tally), |c| {
        c["controls"] = json!([
            { "id": "key", "inputs": ["momentary"], "outputs": ["image"] },
            { "id": "led", "outputs": ["image"] },
        ]);
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(codes(&body), [(json!(["params"]), "badInstance".into())]);
}

/// composition spec §4, §7.3: a shown instance with `forEach` is a page per
/// camera, each with its own params, helpers and owned flows, navigated
/// by `{component, item}`.
#[tokio::test(flavor = "multi_thread")]
async fn a_shown_instance_with_for_each_is_a_page_per_item() {
    let server = Server::start();
    let addr = server.listen().await;
    let home = create(&server, "/components", "component", deck_page("Home")).await;
    let template = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Camera page", "controls": keys(15),
            "params": { "camera": { "type": "string", "required": true } },
            "bindings": [{
                "id": "look", "control": "k0",
                "props": { "label": { "ref": { "scope": "params", "path": ["camera"] } } },
                "helpers": { "latched": { "value": { "use": "toggle" } } },
            }],
        }),
    )
    .await;
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Pick", "enabled": true, "concurrency": "parallel", "owner": id(&template),
            "triggers": [{ "kind": "event", "from": { "controls": "k0" }, "event": "press" }],
            "body": [{ "id": "pick", "kind": "set", "path": "vars.selected", "value": "params.camera" }],
        }),
    )
    .await;
    let pages = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Cam pages", "template": id(&template), "show": {},
            "forEach": { "items": { "ref": { "root": "vars", "path": ["cams"] } } },
            "params": { "camera": { "expr": "item" } },
        }),
    )
    .await;
    assert_eq!(pages["forEach"]["items"]["ref"]["path"], json!(["cams"]));
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&home) }),
    )
    .await;
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    server
        .eventually(WAIT, "the deck to attach", || async {
            (server.value("surface.fohDeck.current.main").await == Some(json!("home")))
                .then_some(())
        })
        .await;

    set_cams(&server, &["Cam A", "Cam B"]).await;
    let item = |cam: &str, rest: &str| format!("component.camPages.items[\"{cam}\"].{rest}");
    for cam in ["Cam A", "Cam B"] {
        let path = item(cam, "params.camera");
        server
            .eventually(WAIT, &path, || async {
                (server.value(&path).await == Some(json!(cam))).then_some(())
            })
            .await;
    }

    // Navigating needs the item, and one the list has.
    let uri = format!("/surfaces/{}/current", id(&deck));
    let (status, body) = server.post(&uri, json!({ "component": id(&pages) })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "unknownItem");
    let (status, body) = server
        .post(&uri, json!({ "component": id(&pages), "item": "Cam Z" }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "unknownItem");
    let (status, body) = server
        .post(&uri, json!({ "component": id(&pages), "item": "Cam B" }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["item"], "Cam B");
    assert_eq!(
        server.value("surface.fohDeck.current.main").await,
        Some(json!("camPages[\"Cam B\"]"))
    );
    press_for(&server, &mut ws, "k0", "Cam B", 1.0).await;
    let latched = item("Cam B", "controls.k0.latched");
    server
        .eventually(WAIT, &latched, || async {
            (server.value(&latched).await == Some(json!(true))).then_some(())
        })
        .await;
    let problems = server.get("/components/problems").await;
    assert_eq!(problems, json!([]), "{problems}");

    // A flow navigates to the other camera's page with `core`.
    let go = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Go to A", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [{
                "id": "nav", "kind": "action", "target": { "surface": id(&deck) }, "action": "navigate",
                "params": { "component": id(&pages), "item": "Cam A" },
            }],
        }),
    )
    .await;
    let info = run_flow(&server, &go).await;
    assert_eq!(info["status"], "ok", "{info}");
    press_for(&server, &mut ws, "k0", "Cam A", 2.0).await;

    // Its item leaving the list takes the page away, journaled.
    set_cams(&server, &["Cam B"]).await;
    server
        .eventually(WAIT, "Cam A's page to go", || async {
            (server.value("surface.fohDeck.current.main").await == Some(Value::Null)).then_some(())
        })
        .await;
    let journal = server
        .get(&format!(
            "/journal?from=1&limit=2000&instance={}",
            id(&pages)
        ))
        .await;
    assert!(
        journal
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "instance.removed" && e["instance"][0]["key"] == "Cam A"),
        "{journal}"
    );

    // Only an instance has `forEach`, and it lists `items`.
    let (status, body) = server
        .post(
            "/components",
            json!({ "name": "Bad", "controls": [], "forEach": { "items": [] } }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body) = edit(&server, id(&pages), |c| {
        c["forEach"] = json!({ "targets": "nope" });
    })
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        codes(&body),
        [(json!(["forEach", "targets"]), "unknownConnection".into())]
    );
}

/// composition spec §7.3, §8.2: a shown instance and a child with
/// `forEach` over targets have an item per connection the selector picks,
/// keyed by its ID, and one more when a connection is added.
#[tokio::test(flavor = "multi_thread")]
async fn component_lists_over_targets_follow_the_connections() {
    let server = Server::start();
    let vh1 = videohub(&server, "vh1").await;
    let hub_key = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Hub key",
            "controls": [{ "id": "key", "inputs": ["momentary"], "outputs": ["image"] }],
            "params": { "hub": { "type": "string", "required": true } },
            "bindings": [{
                "id": "look", "control": "key",
                "props": { "label": { "ref": { "scope": "params", "path": ["hub"] } } },
            }],
        }),
    )
    .await;
    create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Hubs", "controls": keys(15), "show": {},
            "children": { "keys": {
                "template": id(&hub_key),
                "forEach": { "targets": { "plugin": "io.covalence.videohub" } },
                "over": { "region": { "x": 0, "y": 0, "w": 5, "h": 1 } },
                "params": { "hub": { "expr": "item.conn" } },
            } },
        }),
    )
    .await;
    let hub_page = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Hub page", "controls": keys(15),
            "params": { "hub": { "type": "string", "required": true } },
        }),
    )
    .await;
    create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Hub pages", "template": id(&hub_page), "show": {},
            "forEach": { "targets": { "plugin": "io.covalence.videohub" } },
            "params": { "hub": { "expr": "item.conn" } },
        }),
    )
    .await;
    let listed = |conn: String| {
        let server = &server;
        async move {
            for path in [
                format!("component.hubs.parts.keys.items[\"{conn}\"].params.hub"),
                format!("component.hubPages.items[\"{conn}\"].params.hub"),
            ] {
                server
                    .eventually(WAIT, &path, || async {
                        (server.value(&path).await == Some(json!(conn))).then_some(())
                    })
                    .await;
            }
        }
    };
    listed(vh1.clone()).await;
    let vh2 = videohub(&server, "vh2").await;
    listed(vh2).await;

    // Custom connections are targets too: a page per instance of a template.
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({
                "name": "Monitor", "alias": "monitor",
                "params": { "hub": { "kind": "target", "constraint": { "plugin": "io.covalence.videohub" }, "required": true } },
                "state": { "source": { "value": { "expr": "target(params.hub).outputs[1].source" } } },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let monitor = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({ "name": "Mon A", "alias": "monA", "template": monitor, "params": { "hub": { "conn": vh1 } } }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mon_a = body["customConnection"]["id"].as_str().unwrap().to_owned();
    create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Monitor pages", "template": id(&hub_page), "show": {},
            "forEach": { "targets": { "template": monitor } },
            "params": { "hub": { "expr": "target(item).alias" } },
        }),
    )
    .await;
    let path = format!("component.monitorPages.items[\"{mon_a}\"].params.hub");
    server
        .eventually(WAIT, &path, || async {
            (server.value(&path).await == Some(json!("monA"))).then_some(())
        })
        .await;
    let problems = server.get("/components/problems").await;
    assert_eq!(problems, json!([]), "{problems}");
}

/// composition spec §6: a custom connection and its instance come back after a
/// restart, under their aliases, with their state.
#[tokio::test(flavor = "multi_thread")]
async fn custom_connections_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let start = || {
        Server::with_app(
            App::start(Config {
                data_dir: dir.path().to_owned(),
                root: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
                plugins: Config::default_plugins(),
                deno: "deno".into(),
                devices: Default::default(),
            })
            .unwrap(),
        )
    };
    let server = start();
    let template = create(
        &server,
        "/custom-connections",
        "customConnection",
        json!({
            "name": "Camera", "alias": "camera",
            "params": { "label": { "type": "string", "required": true } },
            "state": { "tally.label": { "value": { "expr": "params.label + '!'" } } },
        }),
    )
    .await;
    create(
        &server,
        "/custom-connections",
        "customConnection",
        json!({ "name": "Cam A", "alias": "camA", "template": id(&template), "params": { "label": "A" } }),
    )
    .await;
    server
        .eventually(WAIT, "camA.tally.label", || async {
            (server.value("camA.tally.label").await == Some(json!("A!"))).then_some(())
        })
        .await;
    // An abstract template isn't a connection itself.
    let aliases: Vec<Value> = server
        .get("/connections")
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["alias"].clone())
        .collect();
    assert!(
        aliases.contains(&json!("camA")) && aliases.contains(&json!("camera")),
        "both are listed: {aliases:?}"
    );
    assert_eq!(
        server
            .app
            .evaluate("typeof camera === 'undefined'", None)
            .value,
        Ok(Some(true.into()))
    );
    drop(server);

    let server = start();
    server
        .eventually(WAIT, "camA.tally.label after a restart", || async {
            (server.value("camA.tally.label").await == Some(json!("A!"))).then_some(())
        })
        .await;
}

/// A reducer the project defines, counting presses round a cycle.
const CYCLE: &str = r#"export default defineTransform({
  id: "cycle",
  version: 1,
  kind: "reducer",
  options: { size: { type: "integer", default: 3 } },
  steps: { on: ["press"] },
  result: { type: "integer" },
  events: { wrapped: {} },
  init: () => 0,
  step: (state, { event, options }) => {
    if (event === undefined) return undefined;
    const next = (state + 1) % options.size;
    return { state: next, value: next, events: next === 0 ? ["wrapped"] : [] };
  },
});"#;

/// dataflow spec §4.4: the transform editor's test bench runs a definition
/// that isn't saved over a sequence of steps, and says where one fails.
#[tokio::test(flavor = "multi_thread")]
async fn the_transform_test_bench_traces_steps() {
    let server = Server::start();
    let (status, body) = server
        .post(
            "/transforms/test",
            json!({
                "source": CYCLE,
                "options": { "size": 2 },
                "steps": [{ "event": "press" }, { "event": "press" }, {}],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["id"], "cycle", "{body}");
    assert_eq!(body["definition"]["events"], json!({ "wrapped": {} }));
    let values: Vec<&Value> = body["trace"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["value"])
        .collect();
    assert_eq!(
        values,
        [&json!(0), &json!(1), &json!(0), &json!(0)],
        "{body}"
    );
    assert_eq!(body["trace"][2]["events"], json!([{ "name": "wrapped" }]));
    assert!(body.get("error").is_none(), "{body}");

    // A step that throws stops the trace there.
    let throws = CYCLE.replace(
        "if (event === undefined) return undefined;",
        "if (state === 1) throw new Error(\"boom\");",
    );
    let (_, body) = server
        .post(
            "/transforms/test",
            json!({ "source": throws, "steps": [{ "event": "press" }, { "event": "press" }] }),
        )
        .await;
    assert_eq!(body["trace"].as_array().unwrap().len(), 2, "{body}");
    assert_eq!(body["error"]["at"], 1, "{body}");

    // One that doesn't load says so.
    let (_, body) = server
        .post(
            "/transforms/test",
            json!({ "source": "export default 3 +" }),
        )
        .await;
    assert_eq!(body["error"]["at"], "source", "{body}");
    assert_eq!(body["definition"], Value::Null);
}

/// dataflow spec §4.4: a project transform, `project/<slug>`, used as a
/// key's helper. It runs in the core's sandbox, comes back after a
/// restart before the page that uses it, and stays while it's used. Its
/// option is named `to`, which a helper's source under `value` can have
/// (dataflow §5), and a stateless helper is a value at its control.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_transform_is_a_helper() {
    let dir = tempfile::tempdir().unwrap();
    let start = || {
        Server::with_app(
            App::start(Config {
                data_dir: dir.path().to_owned(),
                root: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
                plugins: Config::default_plugins(),
                deno: "deno".into(),
                devices: Default::default(),
            })
            .unwrap(),
        )
    };
    let server = start();
    let addr = server.listen().await;
    // One that doesn't load, or isn't a reducer, is refused.
    let (status, body) = server
        .post(
            "/transforms",
            json!({ "name": "Broken", "source": "export default 3 +" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let stateless = CYCLE.replace("kind: \"reducer\"", "kind: \"stateless\"");
    let (status, body) = server
        .post(
            "/transforms",
            json!({ "name": "Flat", "source": stateless }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    let cycle = create(
        &server,
        "/transforms",
        "transform",
        json!({ "name": "Cycle", "source": CYCLE.replace("size", "to") }),
    )
    .await;
    assert_eq!(cycle["slug"], "cycle");
    let page = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Home", "controls": keys(15), "show": {},
            "bindings": [{
                "id": "k0", "control": "k0", "props": { "label": "Cue" },
                "helpers": {
                    "step": { "value": { "use": "project/cycle", "to": 2 } },
                    "two": { "value": { "expr": "1 + 1" } },
                },
            }],
        }),
    )
    .await;
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&page) }),
    )
    .await;
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    let step = "component.home.controls.k0.step";
    server
        .eventually(WAIT, step, || async {
            (server.value(step).await == Some(json!(0))).then_some(())
        })
        .await;
    assert_eq!(
        server.value("component.home.controls.k0.two").await,
        Some(json!(2))
    );
    send(&mut ws, input("fohDeck", "k0", "down", 1.0)).await;
    send(&mut ws, input("fohDeck", "k0", "up", 1.1)).await;
    server
        .eventually(WAIT, "one press", || async {
            (server.value(step).await == Some(json!(1))).then_some(())
        })
        .await;
    send(&mut ws, input("fohDeck", "k0", "down", 2.0)).await;
    send(&mut ws, input("fohDeck", "k0", "up", 2.1)).await;
    server
        .eventually(WAIT, "round to 0", || async {
            (server.value(step).await == Some(json!(0))).then_some(())
        })
        .await;
    assert_eq!(
        server.delete(&format!("/transforms/{}", id(&cycle))).await,
        StatusCode::CONFLICT
    );
    drop(ws);
    server.stop().await;

    // After a restart the page loads with it, and the helper is there.
    let server = start();
    server
        .eventually(WAIT, "the helper after a restart", || async {
            (server.value(step).await == Some(json!(0))).then_some(())
        })
        .await;
    let problems = server.get("/components/problems").await;
    assert_eq!(problems, json!([]), "{problems}");
}

/// plugin protocol spec §4, dataflow spec §4.4: a test plugin ships a
/// component and a transform. The component is a child on a page; its
/// helper is the plugin's transform, named `<plugin id>/<id>`, which runs in
/// the core's sandbox, so it counts presses with the plugin host stopped.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_ships_a_component_and_a_transform() {
    let server = Server::start_with(&["io.covalence.test.showsim@0.1.0=plugins/showsim/mod.ts"]);
    let addr = server.listen().await;
    let key = "io.covalence.test.showsim/contactKey";
    let listed = server
        .eventually(WAIT, "the plugin's component", || async {
            let all = server.get("/components").await;
            all.as_array()?.iter().find(|c| c["id"] == key).cloned()
        })
        .await;
    assert_eq!(listed["name"], "Contact key");
    let page = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Home", "controls": keys(15), "show": {},
            "children": { "contact": { "template": key, "controls": { "key": "k2" } } },
        }),
    )
    .await;
    let deck = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&page) }),
    )
    .await;
    let mut ws = connect(&addr, id(&deck)).await;
    send(&mut ws, attach("fohDeck")).await;
    let count = "component.home.parts.contact.controls.key.count";
    server
        .eventually(WAIT, count, || async {
            (server.value(count).await == Some(json!(0))).then_some(())
        })
        .await;
    send(&mut ws, input("fohDeck", "k2", "down", 1.0)).await;
    send(&mut ws, input("fohDeck", "k2", "up", 1.1)).await;
    server
        .eventually(WAIT, "one press", || async {
            (server.value(count).await == Some(json!(1))).then_some(())
        })
        .await;

    // With the plugin host paused, the transform still runs in the core.
    let pid = server.get("/health").await["host"]["pid"].as_u64().unwrap();
    let signal = |sig: &str| {
        std::process::Command::new("kill")
            .args([sig, &pid.to_string()])
            .status()
            .unwrap()
    };
    assert!(signal("-STOP").success());
    send(&mut ws, input("fohDeck", "k2", "down", 2.0)).await;
    send(&mut ws, input("fohDeck", "k2", "up", 2.1)).await;
    let counted = server
        .eventually(WAIT, "a press with the host paused", || async {
            (server.value(count).await == Some(json!(2))).then_some(())
        })
        .await;
    let _ = signal("-CONT");
    let _ = counted;
    let problems = server.get("/components/problems").await;
    assert_eq!(problems, json!([]), "{problems}");
}

/// composition spec §5: Detach turns a component instance, a `forEach`
/// instance and a child into plain components with no link back, each with
/// copies of the template's owned flows; the template can then go.
#[tokio::test(flavor = "multi_thread")]
async fn detach_makes_plain_components() {
    let server = Server::start();
    let template = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Camera page", "controls": keys(15),
            "params": { "camera": { "type": "string", "required": true } },
            "bindings": [{ "id": "look", "control": "k0", "props": { "label": { "ref": { "scope": "params", "path": ["camera"] } } } }],
        }),
    )
    .await;
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Pick", "enabled": true, "concurrency": "parallel", "owner": id(&template),
            "triggers": [{ "kind": "event", "from": { "controls": "k0" }, "event": "press" }],
            "body": [{ "id": "pick", "kind": "set", "path": "vars.selected", "value": "params.camera" }],
        }),
    )
    .await;
    let single = create(
        &server,
        "/components",
        "component",
        json!({ "name": "Cam A page", "template": id(&template), "params": { "camera": "Cam A" }, "show": {} }),
    )
    .await;
    set_cams(&server, &["Cam B", "Cam C"]).await;
    let pages = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Cam pages", "template": id(&template), "show": {},
            "forEach": { "items": { "ref": { "root": "vars", "path": ["cams"] } } },
            "params": { "camera": { "expr": "item" } },
        }),
    )
    .await;
    server
        .eventually(WAIT, "the items", || async {
            server
                .value("component.camPages.items[\"Cam C\"].params.camera")
                .await
                .or(None)
        })
        .await;

    // An instance keeps its ID, takes its template's body, and its binding
    // becomes its own param's default.
    let (status, body) = server
        .post(&format!("/components/{}/detach", id(&single)), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let plain = server.get(&format!("/components/{}", id(&single))).await;
    assert!(plain.get("template").is_none(), "{plain}");
    assert_eq!(plain["params"]["camera"]["default"], "Cam A");
    assert_eq!(plain["bindings"][0]["id"], "look");
    assert_eq!(body["flows"].as_array().unwrap().len(), 1);
    assert_eq!(body["flows"][0]["owner"], id(&single));

    // A `forEach` instance becomes one plain component per item, and goes.
    let (status, body) = server
        .post(&format!("/components/{}/detach", id(&pages)), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let made = body["components"].as_array().unwrap();
    let names: Vec<&str> = made.iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Cam pages Cam B", "Cam pages Cam C"]);
    // `{expr: "item"}`, with the item written in (composition spec §5).
    let default = made[1]["params"]["camera"]["default"]["expr"]
        .as_str()
        .unwrap();
    assert!(default.contains("(\"Cam C\", 1, \"Cam C\")"), "{default}");
    assert_eq!(body["flows"].as_array().unwrap().len(), 2);
    let (status, _) = server
        .call(Method::GET, &format!("/components/{}", id(&pages)), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Nothing links back, so the template can be deleted; the copies stay.
    assert!(
        server
            .delete(&format!("/components/{}", id(&template)))
            .await
            .is_success()
    );
    let flows = server.get("/flows").await;
    assert_eq!(
        flows
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["name"] == "Pick")
            .count(),
        3,
        "{flows}"
    );

    // A child becomes a child of its own copy of its template.
    let key = create(
        &server,
        "/components",
        "component",
        json!({ "name": "Tally key", "controls": [{ "id": "key", "inputs": ["momentary"], "outputs": ["image"] }],
                "bindings": [{ "id": "look", "control": "key", "props": { "label": "T" } }] }),
    )
    .await;
    let page = create(
        &server,
        "/components",
        "component",
        json!({ "name": "Strip page", "controls": keys(15), "show": {},
                "children": { "tally": { "template": id(&key), "controls": { "key": "k3" } } } }),
    )
    .await;
    let (status, body) = server
        .post(
            &format!("/components/{}/children/tally/detach", id(&page)),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let copy = body["component"]["id"].as_str().unwrap();
    assert_ne!(copy, id(&key));
    let page = server.get(&format!("/components/{}", id(&page))).await;
    assert_eq!(page["children"]["tally"]["template"], copy);
    assert_eq!(
        page["children"]["tally"]["controls"],
        json!({ "key": "k3" })
    );
    assert!(
        server
            .delete(&format!("/components/{}", id(&key)))
            .await
            .is_success()
    );
    let problems = server.get("/components/problems").await;
    assert_eq!(problems, json!([]), "{problems}");
}
