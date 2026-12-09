//! The composition milestone's "Done when" list
//! (docs/milestones/m9-composition.md), and M11's components with their own
//! state, events and actions and custom connections made of parts
//! (docs/milestones/m11-one-interface.md), end to end: the real server and
//! plugin host, a virtual deck over its WebSocket, and simulated devices. A
//! Videohub (plugins/videohub) stands in for a PTZ head, whose presets are
//! routes onto one output, and the simulated show (plugins/showsim) for the
//! switcher, a second make of PTZ and the recorders: what's tested is how
//! templates bridge devices, not the devices. Needs `deno` on the PATH.
//!
//! Items covered by narrower tests are named there: `{template}`
//! constraints and selectors (`flows_api`: custom connections), a `forEach`
//! custom connection (`flows_api`), a template's owned flow per shown instance, a
//! component param, a child with `forEach`, a plugin's component and
//! transform, a project transform as a helper and Detach (`surfaces_api`),
//! and a step on "the <plugin> in a variable" (`flows_api`). The key
//! editor's "Tally key, camera = Cam B" is the UI's (surfaces/model.test.ts).

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use axum::http::StatusCode;
use common::Server;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const WAIT: Duration = Duration::from_secs(10);
const SHOW: &str = "io.covalence.test.showsim@0.1.0=plugins/showsim/mod.ts";
const SHOWSIM: &str = "io.covalence.test.showsim";
const VIDEOHUB: &str = "io.covalence.videohub";
const LIVE: &str = "#d00000";
const DARK: &str = "#222222";

fn id(entity: &Value) -> &str {
    entity["id"].as_str().unwrap()
}

async fn create(server: &Server, uri: &str, kind: &str, body: Value) -> Value {
    let (status, saved) = server.post(uri, body).await;
    assert_eq!(status, StatusCode::CREATED, "POST {uri}: {saved}");
    saved[kind].clone()
}

async fn connection(
    server: &Server,
    plugin: &str,
    alias: &str,
    config: Value,
    ready: &str,
) -> String {
    let (status, conn) = server
        .post(
            "/connections",
            json!({ "plugin": plugin, "alias": alias, "config": config }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{conn}");
    let path = format!("{alias}.{ready}");
    server.eventually(WAIT, &path, || server.value(&path)).await;
    conn["id"].as_str().unwrap().to_owned()
}

/// A simulated Videohub: the PTZ head, whose preset `n` routes input `n`.
async fn ptz(server: &Server, alias: &str) -> String {
    connection(
        server,
        VIDEOHUB,
        alias,
        json!({ "host": "h" }),
        "outputs[1].source",
    )
    .await
}

/// A simulated show: a switcher, a second make of PTZ, or a recorder.
async fn show(server: &Server, alias: &str) -> String {
    connection(server, SHOWSIM, alias, json!({}), "program").await
}

async fn until(server: &Server, path: &str, want: Value) {
    server
        .eventually(WAIT, &format!("{path} = {want}"), || async {
            (server.value(path).await == Some(want.clone())).then_some(())
        })
        .await;
}

/// Runs a flow of `body` from the API and waits for it to end well.
async fn run(server: &Server, name: &str, body: Value) -> Value {
    let flow = create(
        server,
        "/flows",
        "flow",
        json!({ "name": name, "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }], "body": body }),
    )
    .await;
    let (status, started) = server
        .post(&format!("/flows/{}/run", id(&flow)), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    let run = started["run"].as_str().unwrap().to_owned();
    let info = server
        .eventually(WAIT, &format!("{name} to finish"), || async {
            let info = server.get(&format!("/runs/{run}")).await;
            info.get("finished").is_some().then_some(info)
        })
        .await;
    assert_eq!(info["status"], "ok", "{name}: {info}");
    info
}

/// Puts the switcher's program on `input`.
async fn cut(server: &Server, switcher: &str, input: u32) {
    let step = json!({ "id": "cut", "kind": "action", "target": { "conn": switcher }, "action": "cut", "params": { "input": input } });
    run(server, &format!("Cut to {input}"), json!([step])).await;
}

async fn journal(server: &Server) -> Vec<Value> {
    server
        .get("/journal?from=1&limit=10000")
        .await
        .as_array()
        .unwrap()
        .clone()
}

/// The "Camera" custom connection template, its owned flows, and the devices its
/// instances are made of.
struct Rig {
    vh: String,
    sw: String,
    rec: String,
    camera: String,
    recall: String,
    take_live: String,
}

/// composition spec §6.7: a camera is a PTZ head, the switcher input it's
/// on, and a recorder. `recallPreset` is a one-action flow the template
/// owns, which passes it on to the head; `takeLive` is one that frames the
/// shot and cuts to it. `flows` are theirs, once they're made.
fn camera_body(flows: Option<(&str, &str)>) -> Value {
    let mut actions = json!({});
    if let Some((recall, take_live)) = flows {
        actions["recallPreset"] = json!({
            "params": { "type": "object", "properties": { "preset": { "type": "integer" } }, "required": ["preset"] },
            "flow": recall,
        });
        actions["takeLive"] = json!({ "params": { "type": "object" }, "flow": take_live });
    }
    json!({
        "name": "Camera", "alias": "camera",
        "params": {
            "ptz": { "kind": "target", "constraint": { "plugin": VIDEOHUB }, "required": true },
            "output": { "type": "integer", "default": 1 },
            "switcher": { "kind": "target", "constraint": { "plugin": SHOWSIM }, "required": true },
            "input": { "type": "integer", "required": true },
            "recorder": { "kind": "target", "constraint": { "plugin": SHOWSIM } },
        },
        "state": { "tally.program": { "value": { "expr": "target(params.switcher).program == params.input" } } },
        "actions": actions,
    })
}

async fn rig(server: &Server) -> Rig {
    let vh = ptz(server, "vh").await;
    let sw = show(server, "sw").await;
    let rec = show(server, "rec").await;
    let camera = create(
        server,
        "/custom-connections",
        "customConnection",
        camera_body(None),
    )
    .await;
    let camera = id(&camera).to_owned();
    let take_live = create(
        server,
        "/flows",
        "flow",
        json!({
            "name": "Take live", "enabled": true, "concurrency": "queue", "owner": camera,
            "triggers": [{ "kind": "action" }],
            "body": [
                {
                    "id": "frame", "kind": "action",
                    "target": { "ref": { "scope": "params", "path": ["ptz"] } },
                    "constraint": { "plugin": VIDEOHUB },
                    "action": "route", "params": { "output": { "expr": "params.output" }, "input": 1 },
                },
                {
                    "id": "cut", "kind": "action",
                    "target": { "ref": { "scope": "params", "path": ["switcher"] } },
                    "constraint": { "plugin": SHOWSIM },
                    "action": "cut", "params": { "input": { "expr": "params.input" } },
                },
            ],
        }),
    )
    .await;
    let take_live = id(&take_live).to_owned();
    let recall = server
        .pass_on(
            &camera,
            "Recall preset",
            json!({ "preset": { "type": "integer", "required": true } }),
            json!({
                "target": { "ref": { "scope": "params", "path": ["ptz"] } },
                "constraint": { "plugin": VIDEOHUB },
                "action": "route", "params": { "output": { "expr": "params.output" }, "input": { "expr": "input.preset" } },
            }),
        )
        .await;
    let (status, body) = server
        .put(
            &format!("/custom-connections/{camera}"),
            camera_body(Some((&recall, &take_live))),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    Rig {
        vh,
        sw,
        rec,
        camera,
        recall,
        take_live,
    }
}

/// An instance of "Camera": `name`, on switcher input `input` and PTZ
/// output `output`.
async fn camera(
    server: &Server,
    rig: &Rig,
    name: &str,
    alias: &str,
    input: u32,
    output: u32,
) -> String {
    let cam = create(
        server,
        "/custom-connections",
        "customConnection",
        json!({
            "name": name, "alias": alias, "template": rig.camera,
            "params": {
                "ptz": { "conn": rig.vh }, "output": output,
                "switcher": { "conn": rig.sw }, "input": input,
                "recorder": { "conn": rig.rec },
            },
        }),
    )
    .await;
    id(&cam).to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn camera_a_is_one_target_over_three_devices() {
    let server = Server::start_with(&[SHOW]);
    let rig = rig(&server).await;
    let cam_a = camera(&server, &rig, "Camera A", "camA", 1, 1).await;

    // Its tally follows the switcher.
    until(&server, "camA.tally.program", json!(true)).await;
    cut(&server, &rig.sw, 2).await;
    until(&server, "camA.tally.program", json!(false)).await;

    // `recallPreset` passes it on to the PTZ head, through a run of its
    // one-action flow; the camera's result is the step's (none, for a
    // route), and `why` on the head's result walks back through the run to
    // the camera's request.
    let preset = json!({ "id": "preset", "kind": "action", "target": { "conn": cam_a }, "action": "recallPreset", "params": { "preset": 4 } });
    let recalled = run(&server, "Recall", json!([preset])).await;
    until(&server, "vh.outputs[1].source", json!(4)).await;
    let ran = server
        .get(&format!("/runs?flow={}@{cam_a}", rig.recall))
        .await;
    assert_eq!(ran.as_array().unwrap().len(), 1, "{ran}");
    let entries = journal(&server).await;
    let camera_result = entries
        .iter()
        .find(|e| e["kind"] == "action.result" && e["origin"]["conn"] == cam_a.as_str())
        .unwrap_or_else(|| panic!("no result from the camera: {entries:?}"));
    assert_eq!(camera_result["data"]["ok"], true, "{camera_result}");
    assert!(
        camera_result["data"]
            .get("result")
            .is_none_or(|r| r == &json!({})),
        "{camera_result}"
    );
    let head_result = entries
        .iter()
        .find(|e| e["kind"] == "action.result" && e["origin"]["conn"] == rig.vh.as_str())
        .unwrap_or_else(|| panic!("no result from the PTZ head: {entries:?}"));
    let why = server
        .get(&format!("/journal/{}/why", head_result["seq"]))
        .await;
    let chain = why.as_array().unwrap();
    let kinds: Vec<(&str, &str)> = chain
        .iter()
        .map(|e| {
            (
                e["kind"].as_str().unwrap(),
                e["data"]["conn"].as_str().unwrap_or(""),
            )
        })
        .collect();
    let head = kinds
        .iter()
        .position(|k| *k == ("action.requested", rig.vh.as_str()));
    let started = kinds.iter().position(|k| k.0 == "run.started");
    let camera = kinds
        .iter()
        .position(|k| *k == ("action.requested", cam_a.as_str()));
    assert!(
        matches!((head, started, camera), (Some(h), Some(s), Some(c)) if s.abs_diff(h) < c.abs_diff(h)),
        "the head's request, then the run, then the camera's: {why}"
    );
    assert_eq!(
        chain[started.unwrap()]["data"]["flow"],
        format!("{}@{cam_a}", rig.recall),
        "{why}"
    );
    assert_eq!(recalled["status"], "ok");

    // `takeLive` runs the flow it owns: the head frames, the switcher cuts.
    let take = json!({
        "id": "take", "kind": "action", "target": { "conn": cam_a },
        "constraint": { "template": rig.camera }, "action": "takeLive", "params": {},
    });
    run(&server, "Take", json!([take])).await;
    until(&server, "vh.outputs[1].source", json!(1)).await;
    until(&server, "sw.program", json!(1)).await;
    until(&server, "camA.tally.program", json!(true)).await;
    let runs = server
        .get(&format!("/runs?flow={}@{cam_a}", rig.take_live))
        .await;
    assert_eq!(runs.as_array().unwrap().len(), 1, "{runs}");

    // `why` on the head's result walks back through the owned flow's run
    // to the custom connection's request.
    let entries = journal(&server).await;
    let result = entries
        .iter()
        .rev()
        .find(|e| e["kind"] == "action.result" && e["origin"]["conn"] == rig.vh.as_str())
        .unwrap_or_else(|| panic!("no result from the PTZ head: {entries:?}"));
    let why = server.get(&format!("/journal/{}/why", result["seq"])).await;
    let chain = why.as_array().unwrap();
    let at = |kind: &str, conn: &str| {
        chain
            .iter()
            .position(|e| e["kind"] == kind && (conn.is_empty() || e["data"]["conn"] == conn))
            .unwrap_or_else(|| panic!("no {kind} {conn} in {why}"))
    };
    let to_head = at("action.requested", &rig.vh);
    let started = at("run.started", "");
    let to_camera = at("action.requested", &cam_a);
    assert!(
        to_camera.abs_diff(to_head) > started.abs_diff(to_head),
        "the run comes between the head's request and the camera's: {why}"
    );
    assert_eq!(
        chain[started]["data"]["flow"],
        format!("{}@{cam_a}", rig.take_live),
        "{why}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_template_edit_reaches_every_camera() {
    let server = Server::start_with(&[SHOW]);
    let rig = rig(&server).await;
    let names = ["Cam A", "Cam B", "Cam C"];
    for (n, (name, alias)) in names.iter().zip(["camA", "camB", "camC"]).enumerate() {
        camera(&server, &rig, name, alias, n as u32 + 1, n as u32 + 1).await;
    }
    until(&server, "camA.tally.program", json!(true)).await;
    until(&server, "camC.tally.program", json!(false)).await;

    // A change to the template changes all three.
    let mut body = camera_body(Some((&rig.recall, &rig.take_live)));
    body["state"]["tally.preview"] = json!({ "value": { "expr": "params.input == 2" } });
    let (status, saved) = server
        .put(&format!("/custom-connections/{}", rig.camera), body.clone())
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    for (alias, preview) in [("camA", false), ("camB", true), ("camC", false)] {
        until(&server, &format!("{alias}.tally.preview"), json!(preview)).await;
    }

    // One that breaks their params is refused, naming them.
    body["params"]["iso"] = json!({ "type": "integer", "required": true });
    let (status, refused) = server
        .put(&format!("/custom-connections/{}", rig.camera), body)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert!(refused.to_string().contains("badInstance"), "{refused}");
    for name in names {
        assert!(refused.to_string().contains(name), "{name}: {refused}");
    }
    let still = server
        .get(&format!("/custom-connections/{}", rig.camera))
        .await;
    assert!(still["params"].get("iso").is_none(), "{still}");
}

/// A virtual deck of 15 keys and what it was last sent per key.
struct Deck {
    ws: Socket,
    /// Its surface's slug.
    slug: String,
    images: BTreeMap<String, String>,
    ts: f64,
}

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

impl Deck {
    async fn attach(server: &Server, start: &str, shown: &str) -> Deck {
        Deck::attach_as(server, "FOH deck", "fohDeck", start, shown).await
    }

    /// A deck named `name`, whose surface's slug is `slug`.
    async fn attach_as(server: &Server, name: &str, slug: &str, start: &str, shown: &str) -> Deck {
        let addr = server.listen().await;
        let surface = create(
            server,
            "/surfaces",
            "surface",
            json!({ "name": name, "model": "virtual.deck15", "startComponent": start }),
        )
        .await;
        let url = format!("ws://{addr}/surface/{}", id(&surface));
        let ws = tokio_tungstenite::connect_async(&url).await.unwrap().0;
        let mut deck = Deck {
            ws,
            slug: slug.to_owned(),
            images: BTreeMap::new(),
            ts: 1.0,
        };
        let controls: Vec<Value> = (0..15)
            .map(|k| {
                json!({
                    "id": format!("k{k}"), "at": { "x": k % 5, "y": k / 5 },
                    "inputs": [{ "kind": "momentary" }],
                    "outputs": [{ "kind": "image", "w": 144, "h": 144, "format": "png" }],
                })
            })
            .collect();
        deck.send(json!({
            "method": "surface.attach",
            "params": { "surface": slug, "model": "virtual.deck15", "name": "Virtual deck", "controls": controls },
        }))
        .await;
        until(
            server,
            &format!("surface.{slug}.current.main"),
            json!(shown),
        )
        .await;
        deck
    }

    async fn send(&mut self, message: Value) {
        self.ws
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
    }

    async fn press(&mut self, control: &str) {
        for kind in ["down", "up"] {
            self.ts += 0.1;
            let params =
                json!({ "surface": self.slug, "control": control, "kind": kind, "ts": self.ts });
            self.send(json!({ "method": "surface.input", "params": params }))
                .await;
        }
    }

    /// Reads draws until each of `want`'s keys was last sent its image.
    async fn shows(&mut self, what: &str, want: &[(&str, String)]) {
        let read = async {
            while !want
                .iter()
                .all(|(k, image)| self.images.get(*k) == Some(image))
            {
                match self.ws.next().await {
                    Some(Ok(Message::Text(text))) => {
                        let m: Value = serde_json::from_str(&text).unwrap();
                        if m["method"] == "surface.draw" {
                            let p = &m["params"];
                            self.images.insert(
                                p["control"].as_str().unwrap().to_owned(),
                                p["image"].as_str().unwrap().to_owned(),
                            );
                        }
                    }
                    Some(Ok(_)) => {}
                    other => panic!("the socket ended waiting for {what}: {other:?}"),
                }
            }
        };
        tokio::time::timeout(WAIT, read)
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
    }
}

/// A key as the editor's preview draws it.
async fn key_image(server: &Server, control: &str, label: &str, background: &str) -> String {
    let binding =
        json!({ "control": control, "props": { "label": label, "background": background } });
    let (status, body) = server
        .post("/components/preview", json!({ "binding": binding }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["image"].as_str().unwrap().to_owned()
}

/// composition spec §8.1: a "Tally key" for one camera, labelled with its
/// name and red while it's on program. Pressing it selects its camera and
/// takes it live.
async fn tally_key(server: &Server, rig: &Rig) -> String {
    let key = create(
        server,
        "/components",
        "component",
        json!({
            "name": "Tally key",
            "controls": [{ "id": "key", "inputs": ["momentary"], "outputs": ["image"] }],
            "params": { "camera": { "kind": "target", "constraint": { "template": rig.camera }, "required": true } },
            "bindings": [{
                "id": "look", "control": "key",
                "props": {
                    "label": { "expr": "target(params.camera).name" },
                    "background": { "use": "rules",
                        "rules": [{ "when": { "expr": "target(params.camera).tally.program" }, "value": LIVE }],
                        "else": DARK },
                },
            }],
        }),
    )
    .await;
    create(
        server,
        "/flows",
        "flow",
        json!({
            "name": "Pick", "enabled": true, "concurrency": "queue", "owner": id(&key),
            "triggers": [{ "kind": "event", "from": { "controls": "key" }, "event": "press" }],
            "body": [
                { "id": "pick", "kind": "set", "path": "vars.selected", "value": "params.camera" },
                {
                    "id": "take", "kind": "action",
                    "target": { "ref": { "scope": "params", "path": ["camera"] } },
                    "constraint": { "template": rig.camera },
                    "action": "takeLive", "params": {},
                },
            ],
        }),
    )
    .await;
    id(&key).to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn four_tally_keys_follow_their_cameras() {
    let server = Server::start_with(&[SHOW]);
    let rig = rig(&server).await;
    let names = ["Cam A", "Cam B", "Cam C", "Cam D"];
    let mut cams = Vec::new();
    for (n, name) in names.iter().enumerate() {
        let alias = format!("cam{}", (b'A' + n as u8) as char);
        cams.push(camera(&server, &rig, name, &alias, n as u32 + 1, n as u32 + 1).await);
    }
    let key = tally_key(&server, &rig).await;
    let children: serde_json::Map<String, Value> = cams
        .iter()
        .enumerate()
        .map(|(n, cam)| {
            (
                format!("tally{n}"),
                json!({ "template": key, "params": { "camera": { "conn": cam } }, "controls": { "key": format!("k{n}") } }),
            )
        })
        .collect();
    let page = create(
        &server,
        "/components",
        "component",
        json!({ "name": "Cameras", "controls": keys(15), "show": {}, "children": children }),
    )
    .await;
    // One trigger on the template hears every key.
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Heard", "enabled": true, "concurrency": "queue",
            "triggers": [{ "kind": "event", "from": { "component": key }, "event": "press" }],
            "body": [{ "id": "note", "kind": "set", "path": "vars.heard", "value": "(vars.heard ?? []).concat([trigger.control])" }],
        }),
    )
    .await;

    let mut deck = Deck::attach(&server, id(&page), "cameras").await;
    let mut want = Vec::new();
    for (n, name) in names.iter().enumerate() {
        let k = format!("k{n}");
        let image = key_image(&server, &k, name, if n == 0 { LIVE } else { DARK }).await;
        want.push((k, image));
    }
    let want_ref: Vec<(&str, String)> = want.iter().map(|(k, i)| (k.as_str(), i.clone())).collect();
    deck.shows("each key's camera, Cam A on program", &want_ref)
        .await;

    // Each key selects its own camera and takes it live, and its tally follows.
    for (n, name) in names.iter().enumerate().skip(1) {
        let k = format!("k{n}");
        deck.press(&k).await;
        until(&server, "vars.selected.conn", json!(cams[n])).await;
        until(&server, "sw.program", json!(n + 1)).await;
        let live = key_image(&server, &k, name, LIVE).await;
        let was = format!("k{}", n - 1);
        let dark = key_image(&server, &was, names[n - 1], DARK).await;
        deck.shows(&format!("{name} on program"), &[(&k, live), (&was, dark)])
            .await;
    }
    deck.press("k0").await;
    until(&server, "vars.heard", json!(["k1", "k2", "k3", "k0"])).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_strip_passes_the_page_instances_camera_to_its_key() {
    let server = Server::start_with(&[SHOW]);
    let rig = rig(&server).await;
    camera(&server, &rig, "Cam A", "camA", 1, 1).await;
    let cam_b = camera(&server, &rig, "Cam B", "camB", 2, 2).await;
    let key = tally_key(&server, &rig).await;
    let camera_param =
        json!({ "kind": "target", "constraint": { "template": rig.camera }, "required": true });
    let passed = json!({ "ref": { "scope": "params", "path": ["camera"] } });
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
            "params": { "camera": camera_param },
            "children": { "tally": { "template": key, "params": { "camera": passed }, "controls": { "key": "tally" } } },
            "bindings": [{ "id": "rec", "control": "rec", "props": { "label": "REC" } }],
        }),
    )
    .await;
    let page = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Camera page", "controls": keys(15),
            "params": { "camera": camera_param },
            "children": { "strip": { "template": id(&strip), "params": { "camera": passed }, "controls": { "tally": "k0", "rec": "k5" } } },
        }),
    )
    .await;
    let page_b = create(
        &server,
        "/components",
        "component",
        json!({ "name": "Page B", "template": id(&page), "params": { "camera": { "conn": cam_b } }, "show": {} }),
    )
    .await;

    // The key's camera is the strip's, which is the page instance's.
    until(
        &server,
        "component.pageB.parts.strip.parts.tally.params.camera.conn",
        json!(cam_b),
    )
    .await;
    let mut deck = Deck::attach(&server, id(&page_b), "pageB").await;
    let off = key_image(&server, "k0", "Cam B", DARK).await;
    deck.shows("Cam B's tally, off", &[("k0", off)]).await;

    // Its owned flow's action is made inside the page instance, the strip
    // and the key.
    deck.press("k0").await;
    until(&server, "sw.program", json!(2)).await;
    let live = key_image(&server, "k0", "Cam B", LIVE).await;
    deck.shows("Cam B's tally, live", &[("k0", live)]).await;
    let entries = journal(&server).await;
    let take = entries
        .iter()
        .find(|e| e["kind"] == "action.requested" && e["data"]["conn"] == cam_b.as_str())
        .unwrap_or_else(|| panic!("no takeLive on Cam B: {entries:?}"));
    let chain: Vec<&Value> = take["instance"]
        .as_array()
        .unwrap_or_else(|| panic!("no chain: {take}"))
        .iter()
        .map(|l| &l["templateName"])
        .collect();
    assert_eq!(
        chain,
        [
            &json!("Camera page"),
            &json!("Camera strip"),
            &json!("Tally key")
        ],
        "{take}"
    );
    let why = server.get(&format!("/journal/{}/why", take["seq"])).await;
    assert!(
        why.as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "event" && e["data"]["event"] == "press"),
        "the press caused it: {why}"
    );

    // A component that contains itself can't be saved.
    let uri = format!("/components/{}", id(&strip));
    let mut selfish = server.get(&uri).await;
    selfish["children"]["again"] = json!({ "template": id(&strip), "params": { "camera": passed }, "controls": { "tally": "tally", "rec": "rec" } });
    let (status, body) = server.put(&uri, selfish).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body.to_string().contains("recursiveTemplate"), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_camera_template_over_two_makes_of_ptz() {
    let server = Server::start_with(&[SHOW]);
    let vh = ptz(&server, "vh").await;
    let other = show(&server, "ptz2").await;
    let template = create(
        &server,
        "/custom-connections",
        "customConnection",
        json!({ "name": "Camera", "alias": "camera", "params": { "ptz": { "kind": "target", "required": true } } }),
    )
    .await;
    let on = |plugin: &str, action: &str, params: Value| {
        json!({
            "id": action, "kind": "action",
            "target": { "ref": { "scope": "params", "path": ["ptz"] } },
            "constraint": { "plugin": plugin }, "action": action, "params": params,
        })
    };
    let recall = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Recall preset", "enabled": true, "concurrency": "queue", "owner": id(&template),
            "triggers": [{ "kind": "action" }],
            "inputs": { "preset": { "type": "integer", "required": true } },
            "body": [{
                "id": "make", "kind": "branch",
                "arms": [
                    { "when": format!("target(params.ptz).plugin == '{VIDEOHUB}'"),
                      "steps": [on(VIDEOHUB, "route", json!({ "output": 1, "input": { "expr": "input.preset" } }))] },
                    { "when": format!("target(params.ptz).plugin == '{SHOWSIM}'"),
                      "steps": [on(SHOWSIM, "cut", json!({ "input": { "expr": "input.preset" } }))] },
                ],
            }],
        }),
    )
    .await;
    let mut body = server
        .get(&format!("/custom-connections/{}", id(&template)))
        .await;
    body["actions"] = json!({ "recallPreset": {
        "params": { "type": "object", "properties": { "preset": { "type": "integer" } }, "required": ["preset"] },
        "flow": id(&recall),
    } });
    let (status, saved) = server
        .put(&format!("/custom-connections/{}", id(&template)), body)
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let mut cams = Vec::new();
    for (name, alias, conn) in [("Cam A", "camA", &vh), ("Cam B", "camB", &other)] {
        let cam = create(
            &server,
            "/custom-connections",
            "customConnection",
            json!({ "name": name, "alias": alias, "template": id(&template), "params": { "ptz": { "conn": conn } } }),
        )
        .await;
        cams.push(id(&cam).to_owned());
    }

    // One page recalls presets on both.
    let page = create(
        &server,
        "/components",
        "component",
        json!({ "name": "Presets", "controls": keys(15), "show": {} }),
    )
    .await;
    for (k, cam, preset) in [("k0", &cams[0], 7), ("k1", &cams[1], 3)] {
        create(
            &server,
            "/flows",
            "flow",
            json!({
                "name": format!("Recall on {k}"), "enabled": true, "concurrency": "queue", "owner": id(&page),
                "triggers": [{ "kind": "event", "from": { "controls": k }, "event": "press" }],
                "body": [{
                    "id": "recall", "kind": "action", "target": { "conn": cam },
                    "constraint": { "template": id(&template) },
                    "action": "recallPreset", "params": { "preset": preset },
                }],
            }),
        )
        .await;
    }
    let mut deck = Deck::attach(&server, id(&page), "presets").await;
    deck.press("k0").await;
    until(&server, "vh.outputs[1].source", json!(7)).await;
    deck.press("k1").await;
    until(&server, "ptz2.program", json!(3)).await;

    // `why` follows the branch to each make's own action.
    let entries = journal(&server).await;
    for (conn, cam) in [(&vh, &cams[0]), (&other, &cams[1])] {
        let to_head = entries
            .iter()
            .find(|e| e["kind"] == "action.requested" && e["data"]["conn"] == conn.as_str())
            .unwrap_or_else(|| panic!("no request to {conn}: {entries:?}"));
        let why = server
            .get(&format!("/journal/{}/why", to_head["seq"]))
            .await;
        assert!(
            why.as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "action.requested" && e["data"]["conn"] == cam.as_str()),
            "{why}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watchdog_per_recorder_follows_the_connections() {
    let server = Server::start_with(&[SHOW]);
    let rec1 = show(&server, "rec1").await;
    let note = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Note", "enabled": true, "concurrency": "queue",
            "triggers": [{ "kind": "call" }],
            "inputs": { "who": { "type": "string", "required": true } },
            "body": [{ "id": "note", "kind": "set", "path": "vars.heard", "value": "(vars.heard ?? []).concat([input.who])" }],
        }),
    )
    .await;
    let watchdog = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Recorder watchdog", "enabled": true, "concurrency": "queue",
            "params": { "recorder": { "kind": "target", "constraint": { "plugin": SHOWSIM }, "required": true } },
            "triggers": [{ "kind": "event", "from": { "target": { "expr": "params.recorder" } }, "event": "contact" }],
            "body": [{ "id": "call", "kind": "call", "flow": id(&note), "inputs": { "who": { "expr": "target(params.recorder).alias" } } }],
        }),
    )
    .await;
    let every = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Every recorder", "enabled": true, "template": id(&watchdog),
            "forEach": { "targets": { "plugin": SHOWSIM } },
            "params": { "recorder": { "ref": { "scope": "item", "path": [] } } },
        }),
    )
    .await;
    let running = |conn: &str| format!("flow.everyRecorder.items[\"{conn}\"].params.recorder.conn");
    until(&server, &running(&rec1), json!(rec1)).await;

    // One connected during the test gets its own.
    let rec2 = show(&server, "rec2").await;
    until(&server, &running(&rec2), json!(rec2)).await;
    // Each recorder's watchdog calls "Note" with its own `who`.
    for (alias, conn, heard) in [
        ("rec2", &rec2, json!(["rec2"])),
        ("rec1", &rec1, json!(["rec2", "rec1"])),
    ] {
        let close = json!({ "id": "close", "kind": "action", "target": { "conn": conn }, "action": "close", "params": {} });
        run(&server, &format!("Close {alias}"), json!([close])).await;
        until(&server, "vars.heard", heard).await;
    }
    for conn in [&rec1, &rec2] {
        let runs = server
            .get(&format!(
                "/runs?instance={}&key={}",
                id(&every),
                common::encode(conn)
            ))
            .await;
        assert_eq!(runs.as_array().unwrap().len(), 1, "{conn}: {runs}");
    }
}

/// composition spec §7.5: a "Camera strip" with a writable `mode`, a
/// computed `live`, a `setMode` action and a `selected` event, made of a
/// key that shows its mode and goes red while its camera is live. `actions`
/// are added once its flow is made.
fn strip_body(camera_template: &str, set_mode: Option<&str>) -> Value {
    let mut body = json!({
        "name": "Camera strip",
        "controls": [{ "id": "tally", "inputs": ["momentary"], "outputs": ["image"] }],
        "params": { "camera": { "kind": "target", "constraint": { "template": camera_template }, "required": true } },
        "state": {
            "mode": { "schema": { "enum": ["tally", "iris"] }, "initial": "tally" },
            "live": { "value": { "expr": "target(params.camera).tally.program" } },
        },
        "events": { "selected": { "from": { "controls": "tally" }, "event": "press" } },
        "bindings": [{
            "id": "look", "control": "tally",
            "props": {
                "label": { "expr": "state.mode" },
                "background": { "use": "rules", "rules": [{ "when": { "expr": "state.live" }, "value": LIVE }], "else": DARK },
            },
        }],
    });
    if let Some(flow) = set_mode {
        body["actions"] = json!({
            "setMode": {
                "params": { "type": "object", "properties": { "mode": { "enum": ["tally", "iris"] } }, "required": ["mode"] },
                "flow": flow,
            },
        });
    }
    body
}

#[tokio::test(flavor = "multi_thread")]
async fn a_strip_has_its_own_state_events_and_actions() {
    let server = Server::start_with(&[SHOW]);
    let rig = rig(&server).await;
    let mut cams = Vec::new();
    for (n, name) in ["Cam A", "Cam B", "Cam C"].iter().enumerate() {
        let alias = format!("cam{}", (b'A' + n as u8) as char);
        cams.push(camera(&server, &rig, name, &alias, n as u32 + 1, n as u32 + 1).await);
    }
    let strip = create(
        &server,
        "/components",
        "component",
        strip_body(&rig.camera, None),
    )
    .await;
    let strip = id(&strip).to_owned();
    let set_mode = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Set mode", "enabled": true, "concurrency": "queue", "owner": strip,
            "inputs": { "mode": { "type": "string", "required": true } },
            "triggers": [{ "kind": "action" }],
            "body": [{ "id": "set", "kind": "set", "path": "state.mode", "value": "input.mode" }],
        }),
    )
    .await;
    let (status, body) = server
        .put(
            &format!("/components/{strip}"),
            strip_body(&rig.camera, Some(id(&set_mode))),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // A page of three strips, and a key that's red while any is live.
    let children: serde_json::Map<String, Value> = cams
        .iter()
        .enumerate()
        .map(|(n, cam)| {
            (
                format!("s{n}"),
                json!({ "template": strip, "params": { "camera": { "conn": cam } }, "controls": { "tally": format!("k{n}") } }),
            )
        })
        .collect();
    let page = create(
        &server,
        "/components",
        "component",
        json!({
            "name": "Cameras", "controls": keys(15), "show": {}, "children": children,
            "state": { "anyLive": { "value": { "expr": "state.parts.s0.live || state.parts.s1.live || state.parts.s2.live" } } },
            "bindings": [{
                "id": "any", "control": "k4",
                "props": {
                    "label": "ANY",
                    "background": { "use": "rules", "rules": [{ "when": { "expr": "state.anyLive" }, "value": LIVE }], "else": DARK },
                },
            }],
        }),
    )
    .await;
    let page = id(&page).to_owned();
    // Heard from every strip, by its template.
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Heard", "enabled": true, "concurrency": "queue",
            "triggers": [{ "kind": "event", "from": { "target": { "template": strip } }, "event": "selected" }],
            "body": [{ "id": "note", "kind": "set", "path": "vars.heard", "value": "(vars.heard ?? []).concat([trigger.source.component])" }],
        }),
    )
    .await;

    let mut deck = Deck::attach(&server, &page, "cameras").await;
    let server_ref = &server;
    let look = |k: &'static str, label: &'static str, bg: &'static str| async move {
        (k, key_image(server_ref, k, label, bg).await)
    };
    let start = vec![
        look("k0", "tally", LIVE).await,
        look("k1", "tally", DARK).await,
        look("k2", "tally", DARK).await,
        look("k4", "ANY", LIVE).await,
    ];
    deck.shows("each strip's mode, Cam A live", &start).await;

    // A key on another deck runs `setMode` on the second strip, by its
    // child identity: only that strip changes.
    let second = format!("{page}/s1");
    let remote = create(
        &server,
        "/components",
        "component",
        json!({ "name": "Remote", "controls": keys(15), "show": {} }),
    )
    .await;
    create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Iris on the second", "enabled": true, "concurrency": "queue", "owner": id(&remote),
            "triggers": [{ "kind": "event", "from": { "controls": "k0" }, "event": "press" }],
            "body": [{
                "id": "mode", "kind": "action", "target": { "component": second },
                "action": "setMode", "params": { "mode": "iris" },
            }],
        }),
    )
    .await;
    let mut remote =
        Deck::attach_as(&server, "Remote deck", "remoteDeck", id(&remote), "remote").await;
    remote.press("k0").await;
    until(&server, "component.cameras.parts.s1.mode", json!("iris")).await;
    for other in ["s0", "s2"] {
        let path = format!("component.cameras.parts.{other}.mode");
        assert_eq!(server.value(&path).await, Some(json!("tally")), "{path}");
    }
    let changed = vec![look("k1", "iris", DARK).await];
    deck.shows("the second strip in iris", &changed).await;
    assert_eq!(deck.images.get("k0"), Some(&start[0].1));
    assert_eq!(deck.images.get("k2"), Some(&start[2].1));

    // Its mode was set by the strip's owned flow, run by the action.
    let entries = journal(&server).await;
    let set = entries
        .iter()
        .rev()
        .find(|e| {
            e["kind"] == "state.patch"
                && e["data"].to_string().contains("\"s1\"")
                && e["data"].to_string().contains("\"mode\"")
        })
        .unwrap_or_else(|| panic!("no write of s1's mode: {entries:?}"));
    let why = server.get(&format!("/journal/{}/why", set["seq"])).await;
    let why = why.as_array().unwrap();
    assert!(
        why.iter().any(|e| e["kind"] == "run.started"),
        "through the owned flow's run: {why:?}"
    );
    assert!(
        why.iter().any(|e| e["kind"] == "action.requested"
            && e["data"]["action"] == "setMode"
            && e["data"]["component"] == second.as_str()),
        "to the action: {why:?}"
    );

    // `selected` fires at each strip's home with its chain, and the
    // template's source hears all three.
    for k in ["k0", "k1", "k2"] {
        deck.press(k).await;
    }
    let heard: Vec<String> = (0..3).map(|n| format!("{page}/s{n}")).collect();
    until(&server, "vars.heard", json!(heard)).await;
    let entries = journal(&server).await;
    let selected = entries
        .iter()
        .find(|e| e["kind"] == "event" && e["data"]["event"] == "selected")
        .unwrap_or_else(|| panic!("no selected: {entries:?}"));
    assert_eq!(
        selected["data"]["path"],
        json!({ "conn": "component", "path": ["cameras", "parts", "s0"] }),
        "{selected}"
    );
    assert_eq!(
        selected["instance"][0]["templateName"], "Camera strip",
        "{selected}"
    );

    // The page's `anyLive` follows its strips.
    cut(&server, &rig.sw, 9).await;
    let none = vec![
        look("k0", "tally", DARK).await,
        look("k4", "ANY", DARK).await,
    ];
    deck.shows("nothing live", &none).await;
    cut(&server, &rig.sw, 2).await;
    let b = vec![
        look("k1", "iris", LIVE).await,
        look("k4", "ANY", LIVE).await,
    ];
    deck.shows("Cam B live", &b).await;

    // State can't be named for what else is at a component's home.
    for reserved in ["params", "controls"] {
        let mut body = strip_body(&rig.camera, Some(id(&set_mode)));
        body["state"][format!("{reserved}.x")] = json!({ "initial": 1 });
        let (status, refused) = server.put(&format!("/components/{strip}"), body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        assert!(refused.to_string().contains("invalid"), "{refused}");
    }
}

/// composition spec §6.8: a "Camera rig" with a camera per seat, its
/// switcher passed down to each, and an `anyLive` that reads its parts.
/// `recall` is added once its flow is made: it recalls a preset on the
/// camera on a switcher input.
fn rig_body(camera_template: &str, recall: Option<&str>) -> Value {
    let mut body = json!({
        "name": "Camera rig", "alias": "cameraRig",
        "params": {
            "switcher": { "kind": "target", "constraint": { "plugin": SHOWSIM }, "required": true },
            "seats": { "type": "array", "required": true },
        },
        "parts": {
            "cams": {
                "template": camera_template,
                "forEach": { "items": { "ref": { "scope": "params", "path": ["seats"] } }, "key": "item.name" },
                "params": {
                    "switcher": { "ref": { "scope": "params", "path": ["switcher"] } },
                    "ptz": { "expr": "item.ptz" },
                    "input": { "expr": "item.input" },
                    "output": { "expr": "item.input" },
                },
            },
        },
        "state": { "anyLive": { "value": { "expr": "parts.cams.some(c => target(c).tally.program)" } } },
    });
    if let Some(flow) = recall {
        body["actions"] = json!({
            "recall": {
                "params": {
                    "type": "object",
                    "properties": { "input": { "type": "integer" }, "preset": { "type": "integer" } },
                    "required": ["input", "preset"],
                },
                "flow": flow,
            },
        });
    }
    body
}

fn seat(name: &str, ptz: &str, input: u32) -> Value {
    json!({ "name": name, "ptz": { "conn": ptz }, "input": input })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rig_is_made_of_a_camera_per_seat() {
    let server = Server::start_with(&[SHOW]);
    let rig = rig(&server).await;
    let seats = create(
        &server,
        "/variables",
        "variable",
        json!({
            "name": "Seats", "schema": { "type": "array" },
            "initial": [seat("Cam A", &rig.vh, 1), seat("Cam B", &rig.vh, 2)],
        }),
    )
    .await;
    let seats = seats["slug"].as_str().unwrap().to_owned();
    let template = create(
        &server,
        "/custom-connections",
        "customConnection",
        rig_body(&rig.camera, None),
    )
    .await;
    let template = id(&template).to_owned();
    let recall = server
        .pass_on(
            &template,
            "Recall on a seat",
            json!({ "input": { "type": "integer", "required": true }, "preset": { "type": "integer", "required": true } }),
            json!({
                "target": { "expr": "parts.cams.find(c => target(c).params.input == input.input)" },
                "constraint": { "template": rig.camera },
                "action": "recallPreset", "params": { "preset": { "expr": "input.preset" } },
            }),
        )
        .await;
    let (status, body) = server
        .put(
            &format!("/custom-connections/{template}"),
            rig_body(&rig.camera, Some(&recall)),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let main = create(
        &server,
        "/custom-connections",
        "customConnection",
        json!({
            "name": "Main rig", "alias": "rig", "template": template,
            "params": {
                "switcher": { "conn": rig.sw },
                "seats": { "ref": { "root": "vars", "path": [seats] } },
            },
        }),
    )
    .await;
    let main = id(&main).to_owned();

    // Each seat's camera follows the switcher, and the rig's `anyLive`
    // reads its cameras.
    until(
        &server,
        "rig.parts.cams.items[\"Cam A\"].tally.program",
        json!(true),
    )
    .await;
    until(
        &server,
        "rig.parts.cams.items[\"Cam B\"].tally.program",
        json!(false),
    )
    .await;
    until(&server, "rig.anyLive", json!(true)).await;
    cut(&server, &rig.sw, 2).await;
    until(
        &server,
        "rig.parts.cams.items[\"Cam A\"].tally.program",
        json!(false),
    )
    .await;
    until(
        &server,
        "rig.parts.cams.items[\"Cam B\"].tally.program",
        json!(true),
    )
    .await;
    cut(&server, &rig.sw, 5).await;
    until(&server, "rig.anyLive", json!(false)).await;

    // Each camera is a connection of its own, listed with its container.
    let cam_b = format!("{main}/cams[\"Cam B\"]");
    let listed = server.get("/connections").await;
    let listed_b = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == cam_b.as_str())
        .unwrap_or_else(|| panic!("Cam B isn't listed: {listed}"));
    assert_eq!(listed_b["alias"], "rig.parts.cams.items[\"Cam B\"]");
    assert_eq!(listed_b["template"], rig.camera.as_str());
    assert_eq!(
        listed_b["part"],
        json!({ "container": main, "slug": "cams" })
    );
    assert_eq!(listed_b["item"]["instance"], format!("{main}/cams"));

    // The rig's action runs its flow, which recalls a preset on one camera,
    // whose own flow passes it on to the PTZ head: `why` walks rig →
    // camera → PTZ.
    let step = json!({ "id": "recall", "kind": "action", "target": { "conn": main }, "action": "recall", "params": { "input": 2, "preset": 4 } });
    run(&server, "Recall on B", json!([step])).await;
    until(&server, "vh.outputs[2].source", json!(4)).await;
    let entries = journal(&server).await;
    let result = entries
        .iter()
        .rev()
        .find(|e| e["kind"] == "action.result" && e["origin"]["conn"] == rig.vh.as_str())
        .unwrap_or_else(|| panic!("no result from the PTZ head: {entries:?}"));
    let why = server.get(&format!("/journal/{}/why", result["seq"])).await;
    let chain = why.as_array().unwrap();
    let at = |kind: &str, conn: &str| {
        chain
            .iter()
            .position(|e| e["kind"] == kind && e["data"]["conn"] == conn)
            .unwrap_or_else(|| panic!("no {kind} {conn} in {why}"))
    };
    let (to_head, to_camera, to_rig) = (
        at("action.requested", &rig.vh),
        at("action.requested", &cam_b),
        at("action.requested", &main),
    );
    assert!(
        to_head.abs_diff(to_camera) < to_head.abs_diff(to_rig),
        "the head's request, then the camera's, then the rig's: {why}"
    );
    let runs: Vec<&str> = chain
        .iter()
        .filter(|e| e["kind"] == "run.started")
        .map(|e| e["data"]["flow"].as_str().unwrap())
        .collect();
    assert!(
        runs.contains(&format!("{}@{cam_b}", rig.recall).as_str())
            && runs.contains(&format!("{recall}@{main}").as_str()),
        "the camera's run and the rig's: {why}"
    );
    // The camera's run is made inside the rig and its seat.
    let camera_run = chain
        .iter()
        .find(|e| {
            e["kind"] == "run.started" && e["data"]["flow"] == format!("{}@{cam_b}", rig.recall)
        })
        .unwrap();
    let links: Vec<(&str, &str)> = camera_run["instance"]
        .as_array()
        .unwrap_or_else(|| panic!("no instance chain: {camera_run}"))
        .iter()
        .map(|l| {
            (
                l["instance"].as_str().unwrap(),
                l["template"].as_str().unwrap(),
            )
        })
        .collect();
    let cams = format!("{main}/cams");
    assert_eq!(
        links,
        vec![
            (main.as_str(), template.as_str()),
            (cams.as_str(), rig.camera.as_str())
        ],
        "{camera_run}"
    );

    // Adding a seat adds a camera, journaled `instance.added`.
    let add = json!({
        "id": "add", "kind": "set", "path": format!("vars.{seats}"),
        "value": json!([seat("Cam A", &rig.vh, 1), seat("Cam B", &rig.vh, 2), seat("Cam C", &rig.vh, 3)]).to_string(),
    });
    run(&server, "Add a seat", json!([add])).await;
    cut(&server, &rig.sw, 3).await;
    until(
        &server,
        "rig.parts.cams.items[\"Cam C\"].tally.program",
        json!(true),
    )
    .await;
    until(&server, "rig.anyLive", json!(true)).await;
    let entries = journal(&server).await;
    let added = entries
        .iter()
        .find(|e| {
            e["kind"] == "instance.added"
                && e["instance"]
                    .as_array()
                    .and_then(|c| c.last())
                    .is_some_and(|l| l["instance"] == cams.as_str() && l["key"] == "Cam C")
        })
        .unwrap_or_else(|| panic!("Cam C wasn't journaled as added: {entries:?}"));
    assert!(added["cause"].is_number(), "{added}");

    // A camera that contains a rig would contain itself.
    let mut looped = camera_body(Some((&rig.recall, &rig.take_live)));
    looped["parts"] = json!({
        "rig": {
            "template": template,
            "params": { "switcher": { "ref": { "scope": "params", "path": ["switcher"] } }, "seats": [] },
        },
    });
    let (status, body) = server
        .put(&format!("/custom-connections/{}", rig.camera), looped)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(
        body["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["code"] == "recursiveTemplate" && e["path"] == json!(["parts"])),
        "{body}"
    );
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_over_a_template_picks_every_camera() {
    let server = Server::start_with(&[SHOW]);
    let rig = rig(&server).await;
    let cam_a = camera(&server, &rig, "Camera A", "camA", 1, 1).await;
    let monitor = create(
        &server,
        "/custom-connections",
        "customConnection",
        json!({
            "name": "Monitor", "alias": "monitor",
            "params": { "cam": { "kind": "target", "constraint": { "template": rig.camera }, "required": true } },
            "state": { "live": { "value": { "expr": "target(params.cam).tally.program" } } },
        }),
    )
    .await;
    let monitor = id(&monitor).to_owned();
    let mons = create(
        &server,
        "/custom-connections",
        "customConnection",
        json!({
            "name": "Monitors", "alias": "mons", "template": monitor,
            "forEach": { "targets": { "template": rig.camera } },
            "params": { "cam": { "ref": { "scope": "item", "path": [] } } },
        }),
    )
    .await;
    let mons = id(&mons).to_owned();
    until(
        &server,
        &format!("mons.items[\"{cam_a}\"].live"),
        json!(true),
    )
    .await;

    // One added during the show is listed too.
    let cam_b = camera(&server, &rig, "Camera B", "camB", 2, 2).await;
    until(
        &server,
        &format!("mons.items[\"{cam_b}\"].live"),
        json!(false),
    )
    .await;
    cut(&server, &rig.sw, 2).await;
    until(
        &server,
        &format!("mons.items[\"{cam_b}\"].live"),
        json!(true),
    )
    .await;
    until(
        &server,
        &format!("mons.items[\"{cam_a}\"].live"),
        json!(false),
    )
    .await;
    let listed = server.get("/connections").await;
    let items = listed
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["item"]["instance"] == mons.as_str())
        .count();
    assert_eq!(items, 2, "{listed}");

    // A list over its own template, or over one that contains it, would
    // pick what it makes.
    let rig_template = create(
        &server,
        "/custom-connections",
        "customConnection",
        json!({
            "name": "Monitor rig", "alias": "monitorRig",
            "parts": { "mon": { "template": monitor, "params": { "cam": { "conn": cam_a } } } },
        }),
    )
    .await;
    for targets in [
        json!({ "template": monitor }),
        json!({ "template": id(&rig_template) }),
    ] {
        let (status, body) = server
            .post(
                "/custom-connections",
                json!({
                    "name": "Loop", "alias": "loopy", "template": monitor,
                    "forEach": { "targets": targets },
                    "params": { "cam": { "ref": { "scope": "item", "path": [] } } },
                }),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["errors"][0]["code"], "recursiveTemplate", "{body}");
        assert_eq!(body["errors"][0]["path"], json!(["forEach", "targets"]));
    }
    server.stop().await;
}
