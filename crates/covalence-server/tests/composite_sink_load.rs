//! A sink driving a composite action at its rate limit, end to end: the cost
//! of every composite action being a run (composition spec §11.17). A
//! virtual deck turns an encoder 100 times a second, a `velocity` helper on
//! it sends to Cam A's `zoom` at the default 20 ms rate limit, and `zoom` is
//! a one-action owned flow on a simulated PTZ (plugins/showsim's `setVolume`
//! stands in for a zoom speed). Meanwhile a key labelled with a switcher's
//! program is timed from a cut to its redraw (the 16 ms budget), and the
//! journal is watched: runs started and finished, how long each took, and
//! what reached the store.
//!
//! Run it in release, for as long as `COVALENCE_LOAD_SECS` says (20 by
//! default; 600 for the full ten minutes), and with `COVALENCE_LOAD_FORWARD=1`
//! for `forward` in place of the flow, to compare:
//! `COVALENCE_LOAD_SECS=600 cargo test --release -p covalence-server --test composite_sink_load -- --ignored --nocapture`.
//! Needs `deno` on the PATH.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use common::Server;
use covalence_core::journal::Record;
use covalence_core::surface::{VirtualLayout, virtual_controls};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio_tungstenite::tungstenite::Message;

const WAIT: Duration = Duration::from_secs(10);
const SHOW: &str = "io.covalence.test.showsim@0.1.0=plugins/showsim/mod.ts";
const SHOWSIM: &str = "io.covalence.test.showsim";
/// The redraw budget (overview spec): a state change to a redrawn key.
const BUDGET: Duration = Duration::from_millis(16);

fn id(entity: &Value) -> &str {
    entity["id"].as_str().unwrap()
}

async fn create(server: &Server, uri: &str, kind: &str, body: Value) -> Value {
    let (status, saved) = server.post(uri, body).await;
    assert_eq!(status, StatusCode::CREATED, "POST {uri}: {saved}");
    saved[kind].clone()
}

async fn show(server: &Server, alias: &str) -> String {
    let (status, conn) = server
        .post(
            "/connections",
            json!({ "plugin": SHOWSIM, "alias": alias, "config": {} }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{conn}");
    let path = format!("{alias}.volume");
    server.eventually(WAIT, &path, || server.value(&path)).await;
    id(&conn).to_owned()
}

fn layout() -> VirtualLayout {
    serde_json::from_value(json!({ "encoders": 1 })).unwrap()
}

async fn image_of(server: &Server, label: &str) -> String {
    let binding = json!({ "control": "k0", "props": { "label": label } });
    let (status, body) = server
        .post("/components/preview", json!({ "binding": binding }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["image"].as_str().unwrap().to_owned()
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn summary(what: &str, mut times: Vec<Duration>) -> Duration {
    times.sort();
    let median = percentile(&times, 0.5);
    println!(
        "{what}: n {}, median {median:?}, p99 {:?}, worst {:?}",
        times.len(),
        percentile(&times, 0.99),
        times.last().copied().unwrap_or_default()
    );
    median
}

/// What the journal saw while the encoder turned.
#[derive(Default)]
struct Seen {
    entries: u64,
    derived: u64,
    sends: u64,
    started: HashMap<String, (u64, Instant)>,
    /// Each finished run: when it finished, and how long it took by the
    /// journal's clock.
    runs: Vec<(Instant, Duration)>,
    failed: u64,
    lagged: u64,
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement: run it in release"]
async fn a_velocity_sink_drives_a_composite_action_within_the_budget() {
    let secs: u64 = std::env::var("COVALENCE_LOAD_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    // `forward` instead of a run, to compare (composition spec §11.17).
    let forward = std::env::var("COVALENCE_LOAD_FORWARD").is_ok_and(|v| v == "1");
    println!(
        "camA.zoom by {}",
        if forward {
            "forward"
        } else {
            "a one-action flow"
        }
    );
    let server = Server::start_with(&[SHOW]);
    let addr = server.listen().await;
    let ptz = show(&server, "ptz").await;
    show(&server, "sw").await;

    // "Camera", whose `zoom` is a one-action owned flow (composition §6.2).
    let camera = create(
        &server,
        "/composites",
        "composite",
        json!({ "name": "Camera", "alias": "camera",
            "params": { "ptz": { "kind": "target", "constraint": { "plugin": SHOWSIM }, "required": true } } }),
    )
    .await;
    let zoom = create(
        &server,
        "/flows",
        "flow",
        json!({
            "name": "Zoom", "enabled": true, "concurrency": "queue", "owner": id(&camera),
            "triggers": [{ "kind": "action" }],
            "inputs": { "speed": { "type": "number", "required": true } },
            "body": [{
                "id": "zoom", "kind": "action",
                "target": { "ref": { "scope": "params", "path": ["ptz"] } },
                "constraint": { "plugin": SHOWSIM },
                "action": "setVolume",
                "params": { "level": { "expr": "Math.min(1, Math.abs(input.speed) / 1000)" } },
            }],
        }),
    )
    .await;
    let mut with_zoom = camera.clone();
    let params = json!({ "type": "object", "properties": { "speed": { "type": "number" } }, "required": ["speed"] });
    with_zoom["actions"] = if forward {
        json!({ "zoom": { "params": params, "forward": {
            "target": { "ref": { "scope": "params", "path": ["ptz"] } },
            "constraint": { "plugin": SHOWSIM },
            "action": "setVolume",
            "params": { "level": { "expr": "Math.min(1, Math.abs(input.speed) / 1000)" } },
        } } })
    } else {
        json!({ "zoom": { "params": params, "flow": id(&zoom) } })
    };
    let (status, body) = server
        .put(&format!("/composites/{}", id(&camera)), with_zoom)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cam = create(
        &server,
        "/composites",
        "composite",
        json!({ "name": "Cam A", "alias": "camA", "template": id(&camera), "params": { "ptz": { "conn": ptz } } }),
    )
    .await;
    let cam = id(&cam).to_owned();

    // The deck: the encoder's speed zooms Cam A, and k0 shows the program.
    let controls: Vec<Value> = virtual_controls(Some(&layout()))
        .iter()
        .map(|c| serde_json::to_value(c.to_control_spec()).unwrap())
        .collect();
    let page = create(
        &server,
        "/components",
        "component",
        Server::page("Cams", json!(controls)),
    )
    .await;
    server
        .bind(
            id(&page),
            json!({ "control": "e0", "helpers": { "speed": { "value": { "use": "velocity" },
                "to": [{ "action": { "target": { "conn": cam }, "action": "zoom", "param": "speed" } }] } } }),
        )
        .await;
    server
        .bind(
            id(&page),
            json!({ "control": "k0", "props": { "label": { "expr": "String(sw.program)" } } }),
        )
        .await;
    let surface = create(
        &server,
        "/surfaces",
        "surface",
        json!({ "name": "FOH deck", "model": "virtual.deck15", "startComponent": id(&page),
            "virtual": { "encoders": 1 } }),
    )
    .await;
    let url = format!("ws://{addr}/surface/{}", id(&surface));
    let ws = tokio_tungstenite::connect_async_with_config(&url, None, true)
        .await
        .unwrap()
        .0;
    let (mut tx, mut rx) = ws.split();
    let attach = json!({ "method": "surface.attach", "params": {
        "surface": "fohDeck", "model": "virtual.deck15", "name": "Virtual deck",
        "controls": virtual_controls(Some(&layout())) } });
    tx.send(Message::text(attach.to_string())).await.unwrap();
    server
        .eventually(WAIT, "the deck attached", || async {
            (server.value("surface.fohDeck.connected").await == Some(json!(true))).then_some(())
        })
        .await;

    // What the deck is drawn, as it arrives.
    let (drawn, mut draws) = tokio::sync::mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(Ok(message)) = rx.next().await {
            if let Message::Text(text) = message {
                let m: Value = serde_json::from_str(&text).unwrap();
                if m["method"] == "surface.draw" && m["params"]["control"] == "k0" {
                    let _ = drawn.send(m["params"]["image"].as_str().unwrap().to_owned());
                }
            }
        }
    });
    let images: Vec<String> = {
        let mut v = Vec::new();
        for input in 0..10 {
            v.push(image_of(&server, &input.to_string()).await);
        }
        v
    };

    // The journal, from here on.
    let seen = Arc::new(Mutex::new(Seen::default()));
    let mut journal = server.app.core().shared().journal.subscribe();
    let watch = {
        let seen = seen.clone();
        let cam = cam.clone();
        tokio::spawn(async move {
            loop {
                let entry = match journal.recv().await {
                    Ok(entry) => entry,
                    Err(RecvError::Lagged(n)) => {
                        seen.lock().unwrap().lagged += n;
                        continue;
                    }
                    Err(RecvError::Closed) => break,
                };
                let mut s = seen.lock().unwrap();
                s.entries += 1;
                if entry.is_derived() {
                    s.derived += 1;
                }
                match &entry.record {
                    Record::ActionRequested(r) if r.conn.as_str() == cam => s.sends += 1,
                    Record::RunStarted(r) => {
                        s.started
                            .insert(r.run.clone(), (entry.mono, Instant::now()));
                    }
                    Record::RunFinished(r) => {
                        if let Some((mono, _)) = s.started.remove(&r.run) {
                            let took = Duration::from_nanos(entry.mono - mono);
                            s.runs.push((Instant::now(), took));
                        }
                        if !matches!(r.status, covalence_core::journal::RunStatus::Ok) {
                            s.failed += 1;
                        }
                    }
                    _ => {}
                }
            }
        })
    };

    // Turn the encoder: 100 turns a second, 1 or 2 detents, so its speed
    // changes on every step and the sink sends at its rate limit.
    let turning = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(10));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut n: u64 = 0;
        loop {
            tick.tick().await;
            n += 1;
            let detents = if n % 3 == 0 { 2 } else { 1 };
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as f64;
            let input = json!({ "method": "surface.input", "params": {
                "surface": "fohDeck", "control": "e0", "kind": "turn", "value": detents, "ts": ts } });
            if tx.send(Message::text(input.to_string())).await.is_err() {
                break;
            }
        }
    });

    // Every half second, a cut, timed to the redrawn key.
    let began = Instant::now();
    let mut redraws = Vec::new();
    let mut input = 1;
    while began.elapsed() < Duration::from_secs(secs) {
        tokio::time::sleep(Duration::from_millis(500)).await;
        input = input % 9 + 1;
        while draws.try_recv().is_ok() {}
        let cut = Instant::now();
        let (status, body) = server
            .post(
                "/actions",
                json!({ "action": "sw.cut", "params": { "input": input } }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let want = &images[input as usize];
        tokio::time::timeout(WAIT, async {
            while draws.recv().await.as_ref() != Some(want) {}
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for k0 to show {input}"));
        redraws.push(cut.elapsed());
    }
    let ran_for = began.elapsed();
    turning.abort();
    // The speed decays to 0 after the last turn, sending as it goes; then
    // the last runs finish.
    server
        .eventually(WAIT, "the speed at 0", || async {
            (server.value("component.cams.controls.e0.speed").await == Some(json!(0))).then_some(())
        })
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    watch.abort();

    let s = std::mem::take(&mut *seen.lock().unwrap());
    let per_sec = |n: u64| n as f64 / ran_for.as_secs_f64();
    println!("ran for {ran_for:?}");
    println!(
        "sink sends to camA.zoom: {} ({:.1}/s); runs finished {}, still running {}, not ok {}",
        s.sends,
        per_sec(s.sends),
        s.runs.len(),
        s.started.len(),
        s.failed
    );
    println!(
        "journal: {} entries ({:.0}/s), {} to the store ({:.0}/s), subscriber lagged by {}",
        s.entries,
        per_sec(s.entries),
        s.entries - s.derived,
        per_sec(s.entries - s.derived),
        s.lagged
    );
    let tenth = ran_for / 10;
    let first: Vec<Duration> = s
        .runs
        .iter()
        .filter(|(at, _)| *at < began + tenth)
        .map(|r| r.1)
        .collect();
    let last: Vec<Duration> = s
        .runs
        .iter()
        .filter(|(at, _)| *at > began + ran_for - tenth)
        .map(|r| r.1)
        .collect();
    summary("zoom runs, first tenth", first);
    summary("zoom runs, last tenth", last);
    let median = summary("cut to redrawn key", redraws);
    let db = server._data.path().join("covalence.db");
    let size = |p: &std::path::Path| std::fs::metadata(p).map_or(0, |m| m.len());
    let wal = db.with_extension("db-wal");
    println!(
        "store: {} KiB, WAL {} KiB",
        size(&db) / 1024,
        size(&wal) / 1024
    );

    assert!(s.sends > 0 && s.started.is_empty(), "runs kept up");
    assert!(forward || s.runs.len() as u64 == s.sends, "a run per send");
    assert_eq!(s.failed, 0);
    if !cfg!(debug_assertions) {
        assert!(median < BUDGET, "median {median:?} over {BUDGET:?}");
    }
    server.stop().await;
}
