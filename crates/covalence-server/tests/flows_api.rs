//! Milestone 3 acceptance over HTTP: the real server, the real Deno plugin
//! host and two Videohubs in simulate mode. Needs `deno` on the PATH.
//!
//! Covers the "Done when" items in docs/milestones/m3-first-flows.md that the
//! API can reach. Concurrency modes are covered in detail by
//! crates/covalence-core/tests/flow_runtime.rs.

use std::time::Duration;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

mod common;
use common::Server;

const WAIT: Duration = Duration::from_secs(10);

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

fn route(id: &str, conn: &str, output: u32, input: u32) -> Value {
    json!({
        "id": id, "kind": "action", "target": { "conn": conn },
        "action": "route", "params": { "output": output, "input": input },
    })
}

/// Saves a flow and returns it as stored.
async fn create(server: &Server, flow: Value) -> Value {
    let (status, body) = server.post("/flows", flow).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["flow"].clone()
}

/// Starts a flow's `api` trigger and returns the run ID.
async fn start(server: &Server, flow: &Value) -> String {
    let (status, body) = server
        .post(
            &format!("/flows/{}/run", flow["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "started", "{body}");
    assert!(body["matched"].is_u64());
    body["run"].as_str().unwrap().to_owned()
}

async fn finished(server: &Server, run: &str) -> Value {
    server
        .eventually(WAIT, &format!("run {run} to finish"), || async {
            let info = server.get(&format!("/runs/{run}")).await;
            info.get("finished").is_some().then_some(info)
        })
        .await
}

/// `kind` of each journal entry in a run, with the step and status of `run.step`.
async fn run_entries(server: &Server, run: &str) -> Vec<String> {
    let journal = server.get("/journal?from=1&limit=1000").await;
    journal
        .as_array()
        .unwrap()
        .iter()
        // A flow's own events (started, finished) are covered in core.
        .filter(|e| {
            e["run"] == run && !(e["kind"] == "event" && e["data"]["path"]["conn"] == "flow")
        })
        .map(|e| match e["kind"].as_str().unwrap() {
            "run.step" => format!(
                "run.step {} {}",
                e["data"]["step"].as_str().unwrap(),
                e["data"]["status"].as_str().unwrap()
            ),
            "run.finished" => format!("run.finished {}", e["data"]["status"].as_str().unwrap()),
            kind => kind.to_owned(),
        })
        .collect()
}

async fn why_kinds(server: &Server, seq: u64) -> Vec<String> {
    let chain = server.get(&format!("/journal/{seq}/why")).await;
    chain
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn flows_over_http() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let vh2 = videohub(&server, "vh2").await;

    // Done when 1: create, list, read. The slug comes from the name.
    let route_twice = create(
        &server,
        json!({
            "name": "Route twice",
            "enabled": true,
            "triggers": [{ "kind": "api" }],
            "concurrency": "parallel",
            "body": [route("route1", &vh, 1, 3), { "id": "wait1", "kind": "wait", "for": "1s" }, route("route2", &vh, 1, 4)],
        }),
    )
    .await;
    assert_eq!(route_twice["slug"], "routeTwice");
    let id = route_twice["id"].as_str().unwrap();
    assert_eq!(server.get(&format!("/flows/{id}")).await, route_twice);
    assert_eq!(server.get("/flows").await, json!([route_twice]));
    assert_eq!(
        server.value("flow.routeTwice.running").await,
        Some(json!(0))
    );

    // Done when 2: a run journals every step, and the route reads 3, then 4.
    let run = start(&server, &route_twice).await;
    server
        .eventually(WAIT, "vh.outputs[1].source = 3", || async {
            (server.value("vh.outputs[1].source").await == Some(json!(3))).then_some(())
        })
        .await;
    let info = finished(&server, &run).await;
    assert_eq!(info["status"], "ok", "{info}");
    assert_eq!(server.value("vh.outputs[1].source").await, Some(json!(4)));
    assert_eq!(
        run_entries(&server, &run).await,
        [
            "run.started",
            "run.step route1 started",
            "action.requested",
            "action.dispatched",
            "state.patch",
            "event",
            "action.result",
            "run.step route1 done",
            "run.step wait1 started",
            "run.step wait1 done",
            "run.step route2 started",
            "action.requested",
            "action.dispatched",
            "state.patch",
            "event",
            "action.result",
            "run.step route2 done",
            "run.finished ok",
        ]
    );

    // Done when 6: flow status in state.
    assert_eq!(
        server.value("flow.routeTwice.running").await,
        Some(json!(0))
    );
    assert_eq!(
        server.value("flow.routeTwice.lastRun.status").await,
        Some(json!("ok"))
    );
    let all = server.get("/state").await;
    assert!(
        all.as_array()
            .unwrap()
            .iter()
            .any(|l| l["path"] == "flow.routeTwice.running"),
        "GET /state includes the flow root"
    );

    // Done when 3: an event trigger on vh routes vh2, and why walks back to
    // the API call that moved vh.
    let follow = create(
        &server,
        json!({
            "name": "Follow vh",
            "enabled": true,
            "triggers": [{ "kind": "event", "from": { "target": vh }, "event": "routeChanged" }],
            "concurrency": "queue",
            "body": [route("follow1", &vh2, 1, 2)],
        }),
    )
    .await;
    let follow_id = follow["id"].as_str().unwrap();
    let (status, outcome) = server
        .post(
            "/actions",
            json!({ "action": "vh.route", "params": { "output": 2, "input": 5 } }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{outcome}");
    let follower = server
        .eventually(WAIT, "the follow flow to run", || async {
            let runs = server.get(&format!("/runs?flow={follow_id}")).await;
            runs[0]["run"].as_str().map(str::to_owned)
        })
        .await;
    assert_eq!(finished(&server, &follower).await["status"], "ok");
    assert_eq!(server.value("vh2.outputs[1].source").await, Some(json!(2)));
    let journal = server.get("/journal?from=1&limit=1000").await;
    let result = journal
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["run"] == follower.as_str() && e["kind"] == "action.result")
        .unwrap()["seq"]
        .as_u64()
        .unwrap();
    assert_eq!(
        why_kinds(&server, result).await,
        [
            "action.result",
            "action.requested",
            "run.step",
            "run.started",
            "trigger.matched",
            "event",
            "action.requested",
        ]
    );
    let chain = server.get(&format!("/journal/{result}/why")).await;
    assert_eq!(
        chain.as_array().unwrap().last().unwrap()["origin"],
        json!({ "user": "api", "client": "http" })
    );
    assert_eq!(
        server.delete(&format!("/flows/{follow_id}")).await,
        StatusCode::NO_CONTENT
    );

    // Done when 5: cancel during a wait.
    let slow = create(
        &server,
        json!({
            "name": "Slow", "enabled": true, "triggers": [{ "kind": "api" }],
            "concurrency": "parallel",
            "body": [{ "id": "wait1", "kind": "wait", "for": "1m" }, route("route1", &vh, 1, 1)],
        }),
    )
    .await;
    let run = start(&server, &slow).await;
    server
        .eventually(WAIT, "the wait to start", || async {
            let info = server.get(&format!("/runs/{run}")).await;
            (info["position"] == json!(["wait1"])).then_some(())
        })
        .await;
    let (status, body) = server.post(&format!("/runs/{run}/cancel"), json!({})).await;
    assert_eq!(
        (status, &body["status"]),
        (StatusCode::ACCEPTED, &json!("running")),
        "{body}"
    );
    assert_eq!(finished(&server, &run).await["status"], "cancelled");
    assert_eq!(
        server
            .post(&format!("/runs/{run}/cancel"), json!({}))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        server.post("/runs/nope/cancel", json!({})).await.0,
        StatusCode::NOT_FOUND
    );

    // Done when 5: a failing action fails the run, unless onError continues.
    let mut bad = route("bad", &vh, 99, 1);
    let failing = create(
        &server,
        json!({
            "name": "Failing", "enabled": true, "triggers": [{ "kind": "api" }],
            "concurrency": "parallel", "body": [bad.clone()],
        }),
    )
    .await;
    let info = finished(&server, &start(&server, &failing).await).await;
    assert_eq!(info["status"], "failed");
    assert_eq!(info["error"]["code"], "invalid_params", "{info}");
    assert_eq!(
        server.value("flow.failing.lastRun.error.code").await,
        Some(json!("invalid_params"))
    );

    bad["onError"] = json!("continue");
    let mut tolerant = failing.clone();
    tolerant["body"] = json!([bad, route("good", &vh, 1, 2)]);
    let (status, body) = server
        .put(
            &format!("/flows/{}", failing["id"].as_str().unwrap()),
            tolerant,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let info = finished(&server, &start(&server, &body["flow"]).await).await;
    assert_eq!(info["status"], "ok");

    server.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn flow_requests_are_checked() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;

    // Problems come back per field, errors and warnings apart.
    let (status, body) = server
        .post(
            "/flows",
            json!({
                "name": "Bad", "enabled": true,
                "triggers": [{ "kind": "event", "from": { "target": vh }, "event": "routeChanged" }],
                "concurrency": "parallel",
                "conditions": ["vars.armed &&"],
                "failover": "resume",
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["path"], json!(["failover"]));
    assert_eq!(body["errors"][0]["code"], "unsupported");

    // An expression that doesn't compile points into its source.
    let (status, body) = server
        .post(
            "/flows",
            json!({
                "name": "Bad", "enabled": true, "triggers": [{ "kind": "api" }],
                "concurrency": "parallel", "conditions": ["vars.armed &&"],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["path"], json!(["conditions", 0]));
    assert_eq!(body["errors"][0]["code"], "exprSyntax");
    assert_eq!(body["errors"][0]["at"]["line"], 1, "{body}");

    let (status, body) = server
        .post(
            "/flows",
            json!({
                "name": "Bad params", "enabled": true, "triggers": [{ "kind": "api" }],
                "concurrency": "parallel", "body": [route("r", &vh, 1, 1), { "id": "r", "kind": "wait", "for": "1s" }],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["code"], "duplicateId", "{body}");

    // Warnings don't block a save.
    let (status, body) = server
        .post(
            "/flows",
            json!({
                "name": "Echo", "enabled": true,
                "triggers": [{ "kind": "event", "from": { "target": vh }, "event": "routeChanged" }],
                "concurrency": "ignore", "body": [route("r", &vh, 1, 1)],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["warnings"][0]["code"], "selfTrigger");
    let echo = body["flow"].clone();
    let echo_id = echo["id"].as_str().unwrap();

    // A flow without an api trigger, or a disabled one, can't be run.
    assert_eq!(
        server
            .post(&format!("/flows/{echo_id}/run"), json!({}))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let mut off = echo.clone();
    off["enabled"] = json!(false);
    off["triggers"] = json!([{ "kind": "api" }]);
    assert_eq!(
        server.put(&format!("/flows/{echo_id}"), off).await.0,
        StatusCode::OK
    );
    assert_eq!(
        server
            .post(&format!("/flows/{echo_id}/run"), json!({}))
            .await
            .0,
        StatusCode::CONFLICT
    );

    // A second flow can't take the slug; the URL decides the ID.
    let mut copy = echo.clone();
    copy["id"] = json!("");
    let (status, body) = server.post("/flows", copy.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["code"], "duplicateSlug");
    copy["id"] = json!("01JC0000000000000000000099");
    assert_eq!(
        server
            .put(&format!("/flows/{echo_id}"), copy.clone())
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        server
            .put("/flows/01JC0000000000000000000099", copy)
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // Deleting removes the flow and its state.
    assert_eq!(server.value("flow.echo.running").await, Some(json!(0)));
    assert_eq!(
        server.delete(&format!("/flows/{echo_id}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        server.delete(&format!("/flows/{echo_id}")).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server
            .call(axum::http::Method::GET, &format!("/flows/{echo_id}"), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(server.value("flow.echo.running").await, None);
    assert_eq!(
        server.post("/flows/nope/run", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server
            .call(axum::http::Method::GET, "/runs/nope", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    server.stop().await;
}

// ---------------------------------------------------------------------------
// Milestone 4: expressions (docs/milestones/m4-expressions.md)

async fn evaluate(server: &Server, body: Value) -> Value {
    let (status, out) = server.post("/expressions/evaluate", body).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    out
}

/// `trigger.matched` entries for one flow.
async fn matched_for(server: &Server, flow: &Value) -> Vec<Value> {
    let journal = server.get("/journal?from=1&limit=1000").await;
    journal
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "trigger.matched" && e["data"]["flow"] == flow["id"])
        .cloned()
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn expressions_preview_over_http() {
    let server = Server::start();
    videohub(&server, "vh").await;
    let source: Value = server.value("vh.outputs[1].source").await.unwrap();

    let out = evaluate(&server, json!({ "source": "vh.outputs[1].source + 1" })).await;
    assert_eq!(out["value"], json!(source.as_i64().unwrap() + 1), "{out}");
    assert_eq!(out["reads"], json!(["vh.outputs[1].source"]));

    // A sample trigger, for previewing filters; `undefined` has no value.
    let out = evaluate(
        &server,
        json!({ "source": "trigger.payload.output == 1", "trigger": { "payload": { "output": 1 } } }),
    )
    .await;
    assert_eq!(out["value"], true);
    let out = evaluate(&server, json!({ "source": "vars.nothing" })).await;
    assert!(
        out.get("value").is_none() && out.get("error").is_none(),
        "{out}"
    );

    // Errors carry their code and position; nothing is written.
    let out = evaluate(&server, json!({ "source": "1 +" })).await;
    assert_eq!(out["error"]["code"], "exprSyntax", "{out}");
    assert_eq!(out["error"]["at"]["line"], 1);
    let out = evaluate(&server, json!({ "source": "vars.x = 1" })).await;
    assert_eq!(out["error"]["code"], "exprError", "{out}");
    assert!(server.value("vars.x").await.is_none());
    let out = evaluate(&server, json!({ "source": "while (true) {}" })).await;
    assert_eq!(out["error"]["code"], "exprTimeout", "{out}");

    server.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn expression_params_route_to_a_variable() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;

    // `set` writes the variable; a second step routes to it.
    let flow = create(
        &server,
        json!({
            "name": "Route to next", "enabled": true, "triggers": [{ "kind": "api" }],
            "concurrency": "queue",
            "body": [
                { "id": "pick", "kind": "set", "path": "vars.nextSource", "value": "(vars.nextSource ?? 3) + 1" },
                {
                    "id": "route1", "kind": "action", "target": { "conn": vh }, "action": "route",
                    "params": { "output": 1, "input": { "expr": "vars.nextSource" } },
                },
            ],
        }),
    )
    .await;
    let info = finished(&server, &start(&server, &flow).await).await;
    assert_eq!(info["status"], "ok", "{info}");
    assert_eq!(server.value("vars.nextSource").await, Some(json!(4)));
    server
        .eventually(WAIT, "vh output 1 on 4", || async {
            (server.value("vh.outputs[1].source").await == Some(json!(4))).then_some(())
        })
        .await;

    // A value that fails the action's schema fails the step before the request.
    let bad = create(
        &server,
        json!({
            "name": "Bad input", "enabled": true, "triggers": [{ "kind": "api" }],
            "concurrency": "parallel",
            "body": [{
                "id": "route1", "kind": "action", "target": { "conn": vh }, "action": "route",
                "params": { "output": 1, "input": { "expr": "'four'" } },
            }],
        }),
    )
    .await;
    let run = start(&server, &bad).await;
    let info = finished(&server, &run).await;
    assert_eq!(info["error"]["code"], "invalidParams", "{info}");
    assert!(
        info["error"]["message"].as_str().unwrap().contains("four"),
        "{info}"
    );
    assert!(
        !run_entries(&server, &run)
            .await
            .contains(&"action.requested".to_owned())
    );

    server.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn state_triggers_and_filters_over_http() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let vh2 = videohub(&server, "vh2").await;
    let route_vh = |output: u32, input: u32| json!({ "action": "vh.route", "params": { "output": output, "input": input } });
    let (status, _) = server.post("/actions", route_vh(1, 0)).await;
    assert_eq!(status, StatusCode::OK);

    // Runs once each time vh output 1 becomes 3, and copies it to vh2.
    let follow = create(
        &server,
        json!({
            "name": "On three", "enabled": true,
            "triggers": [{ "kind": "state", "when": "vh.outputs[1].source == 3", "edge": "rising" }],
            "concurrency": "queue",
            "body": [{
                "id": "copy", "kind": "action", "target": { "conn": vh2 }, "action": "route",
                "params": { "output": 1, "input": { "expr": "vh.outputs[1].source" } },
            }],
        }),
    )
    .await;
    server.post("/actions", route_vh(1, 3)).await;
    server
        .eventually(WAIT, "vh2 output 1 on 3", || async {
            (server.value("vh2.outputs[1].source").await == Some(json!(3))).then_some(())
        })
        .await;
    server.post("/actions", route_vh(1, 4)).await;
    server.post("/actions", route_vh(1, 4)).await;
    let matched = matched_for(&server, &follow).await;
    assert_eq!(matched.len(), 1, "{matched:?}");
    let run = server
        .get(&format!("/runs?flow={}", follow["id"].as_str().unwrap()))
        .await;
    let run = finished(&server, run[0]["run"].as_str().unwrap()).await;
    let chain = why_kinds(&server, run["finished"].as_u64().unwrap()).await;
    assert_eq!(
        chain[..3],
        ["run.finished", "run.started", "trigger.matched"]
    );
    assert_eq!(chain[3], "state.patch", "{chain:?}");

    // A filter that leaves out the flow's own change keeps it from looping,
    // live echo or not: one match for one outside route.
    let mirror = create(
        &server,
        json!({
            "name": "Mirror 1 to 2", "enabled": true,
            "triggers": [{
                "kind": "event", "from": { "target": vh }, "event": "routeChanged",
                "filter": "trigger.payload.output == 1",
            }],
            "concurrency": "queue",
            "body": [{
                "id": "mirror", "kind": "action", "target": { "conn": vh }, "action": "route",
                "params": { "output": 2, "input": { "expr": "trigger.payload.input" } },
            }],
        }),
    )
    .await;
    server.post("/actions", route_vh(1, 5)).await;
    server
        .eventually(WAIT, "vh output 2 on 5", || async {
            (server.value("vh.outputs[2].source").await == Some(json!(5))).then_some(())
        })
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(matched_for(&server, &mirror).await.len(), 1);

    server.stop().await;
}

/// A target that follows state (plugin protocol spec §13.9): one flow routes on
/// whichever Videohub a variable holds, and a connection of another plugin
/// fails the step with `no_target` before anything is requested.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_routes_on_the_router_a_variable_holds() {
    let server = Server::start_with(&["io.covalence.test.showsim@0.1.0=plugins/showsim/mod.ts"]);
    let vh = videohub(&server, "vh").await;
    let vh2 = videohub(&server, "vh2").await;
    let (status, sim) = server
        .post(
            "/connections",
            json!({ "plugin": "io.covalence.test.showsim", "alias": "sim", "config": {} }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{sim}");
    let sim = sim["id"].as_str().unwrap().to_owned();
    server
        .eventually(WAIT, "sim's state", || server.value("sim.program"))
        .await;

    // Picks a router, as a key on a "which router" row would.
    let mut picks = 0;
    let mut route_on = async |conn: &str| {
        picks += 1;
        let flow = create(
            &server,
            json!({
                "name": format!("Route {picks}"), "enabled": true, "triggers": [{ "kind": "api" }],
                "concurrency": "queue",
                "body": [
                    { "id": "pick", "kind": "set", "path": "vars.router", "value": format!("'{conn}'") },
                    {
                        "id": "route1", "kind": "action",
                        "target": { "ref": { "root": "vars", "path": ["router"] } },
                        "constraint": { "plugin": "io.covalence.videohub" },
                        "action": "route", "params": { "output": 2, "input": 7 },
                    },
                ],
            }),
        )
        .await;
        let run = start(&server, &flow).await;
        (run.clone(), finished(&server, &run).await)
    };

    for (conn, alias) in [(vh.clone(), "vh"), (vh2.clone(), "vh2")] {
        let (_, info) = route_on(&conn).await;
        assert_eq!(info["status"], "ok", "{info}");
        let path = format!("{alias}.outputs[2].source");
        server
            .eventually(WAIT, &path, || async {
                (server.value(&path).await == Some(json!(7))).then_some(())
            })
            .await;
    }

    let (run, info) = route_on(&sim).await;
    assert_eq!(info["error"]["code"], "no_target", "{info}");
    assert!(
        !run_entries(&server, &run)
            .await
            .contains(&"action.requested".to_owned())
    );

    server.stop().await;
}

/// Flow inputs and outputs over HTTP (flow spec §8.1, §8.3): `POST /flows/{id}/run`
/// takes `{inputs}`, a `call` step routes through the callee, and the
/// runs show what `stop` handed back.
#[tokio::test(flavor = "multi_thread")]
async fn inputs_calls_and_outputs_over_http() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;

    let route_to = create(
        &server,
        json!({
            "name": "Route to", "enabled": true, "concurrency": "queue",
            "triggers": [{ "kind": "call" }, { "kind": "api" }],
            "inputs": {
                "output": { "type": "integer", "minimum": 1, "required": true },
                "input": { "type": "integer", "minimum": 1, "default": 5 },
            },
            "outputs": { "routed": { "type": "string" } },
            "body": [
                {
                    "id": "route1", "kind": "action", "target": { "conn": vh }, "action": "route",
                    "params": { "output": { "expr": "input.output" }, "input": { "expr": "input.input" } },
                },
                { "id": "done", "kind": "stop", "outputs": { "routed": { "expr": "`${input.input} → ${input.output}`" } } },
            ],
        }),
    )
    .await;

    // Straight from the API, with its inputs.
    let (status, body) = server
        .post(
            &format!("/flows/{}/run", route_to["id"].as_str().unwrap()),
            json!({ "inputs": { "output": 3 } }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let info = finished(&server, body["run"].as_str().unwrap()).await;
    assert_eq!(info["status"], "ok", "{info}");
    assert_eq!(info["outputs"], json!({ "routed": "5 → 3" }));
    server
        .eventually(WAIT, "vh output 3 on 5", || async {
            (server.value("vh.outputs[3].source").await == Some(json!(5))).then_some(())
        })
        .await;

    // Inputs that don't fit are refused before anything runs.
    let (status, body) = server
        .post(
            &format!("/flows/{}/run", route_to["id"].as_str().unwrap()),
            json!({ "inputs": { "output": 0 } }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    // From another flow, which takes the outputs.
    let caller = create(
        &server,
        json!({
            "name": "Route two", "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [
                { "id": "first", "kind": "call", "flow": route_to["id"], "inputs": { "output": 2, "input": 6 } },
                { "id": "note", "kind": "set", "path": "vars.routed", "value": "steps.first.result.routed" },
            ],
        }),
    )
    .await;
    let info = finished(&server, &start(&server, &caller).await).await;
    assert_eq!(info["status"], "ok", "{info}");
    assert_eq!(server.value("vars.routed").await, Some(json!("6 → 2")));

    // A call is checked against the flow it calls when it's saved.
    let (status, body) = server
        .post(
            "/flows",
            json!({
                "name": "Bad call", "enabled": true, "concurrency": "ignore",
                "triggers": [{ "kind": "api" }],
                "body": [{ "id": "first", "kind": "call", "flow": route_to["id"], "inputs": { "input": 1 } }],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["code"], "missingInput", "{body}");

    server.stop().await;
}

/// plugin protocol spec §13.9: `target(t)` reads a connection's state and
/// what `sys.connections` says of it, by ID or alias, and a flow can take
/// its target from a variable holding one.
#[tokio::test(flavor = "multi_thread")]
async fn target_reads_a_connection_named_in_state() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let connected = format!("sys.connections[\"{vh}\"].connected");
    server
        .eventually(WAIT, &connected, || async {
            (server.value(&connected).await == Some(json!(true))).then_some(())
        })
        .await;
    let out = evaluate(
        &server,
        json!({ "source": format!(
            "[target({{conn: '{vh}'}}).alias, target('vh').plugin, target('vh').supports('route'), target('vh').outputs[1].source === vh.outputs[1].source, target('core').connected, target(vars.none).connected]"
        ) }),
    )
    .await;
    assert_eq!(
        out["value"],
        json!(["vh", "io.covalence.videohub", true, true, true, false]),
        "{out}"
    );

    // A target held in a variable, read by a flow.
    let flow = create(
        &server,
        json!({
            "name": "Pick", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [
                { "id": "hold", "kind": "set", "path": "vars.hub", "value": format!("({{conn: '{vh}'}})") },
                { "id": "note", "kind": "set", "path": "vars.plugin", "value": "target(vars.hub).plugin" },
            ],
        }),
    )
    .await;
    let run = start(&server, &flow).await;
    let info = finished(&server, &run).await;
    assert_eq!(info["status"], "ok", "{info}");
    assert_eq!(
        server.value("vars.plugin").await,
        Some(json!("io.covalence.videohub"))
    );
    server.stop().await;
}

/// A one-action flow `owner` owns that passes `route` on to the router in
/// `params.hub`, on the instance's output (composition spec §11.17).
async fn route_on(server: &Server, owner: &str) -> String {
    server
        .pass_on(
            owner,
            "Route",
            json!({ "input": { "type": "integer", "required": true } }),
            json!({
                "target": { "ref": { "scope": "params", "path": ["hub"] } },
                "constraint": { "plugin": "io.covalence.videohub" },
                "action": "route",
                "params": { "output": { "expr": "params.output" }, "input": { "expr": "input.input" } },
            }),
        )
        .await
}

/// A `route` action that runs `flow`.
fn route_action(flow: &str) -> Value {
    json!({
        "params": { "type": "object", "properties": { "input": { "type": "integer" } }, "required": ["input"] },
        "flow": flow,
    })
}

/// composition spec §6: a custom connection "Monitor" template over a Videohub
/// output, and an instance of it. Its state follows the router, it's
/// connected while the router is, its `route` passes on to the router with
/// the instance's output, `why` walks from the router's action back to the
/// custom connection's, and a step constrained to the template accepts the instance
/// and refuses the bare router.
#[tokio::test(flavor = "multi_thread")]
async fn a_custom_connection_passes_actions_on_to_the_device_it_is_built_from() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let mut monitor = json!({
        "name": "Monitor", "alias": "monitor",
        "params": {
            "hub": { "kind": "target", "constraint": { "plugin": "io.covalence.videohub" }, "required": true },
            "output": { "type": "integer", "required": true },
        },
        "state": { "source": { "value": { "expr": "target(params.hub).outputs[params.output].source" } } },
    });
    let (status, body) = server.post("/custom-connections", monitor.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let template = body["customConnection"]["id"].as_str().unwrap().to_owned();
    monitor["actions"] = json!({ "route": route_action(&route_on(&server, &template).await) });
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), monitor.clone())
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({
                "name": "Mon A", "alias": "monA", "template": template,
                "params": { "hub": { "conn": vh }, "output": 2 },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mon = body["customConnection"]["id"].as_str().unwrap().to_owned();

    // Its state follows the router, and it's connected while the router is.
    let source = server.value("vh.outputs[2].source").await;
    server
        .eventually(WAIT, "monA.source", || async {
            (server.value("monA.source").await == source).then_some(())
        })
        .await;
    let connected = format!("sys.connections[\"{mon}\"].connected");
    server
        .eventually(WAIT, &connected, || async {
            (server.value(&connected).await == Some(json!(true))).then_some(())
        })
        .await;
    let listed = server.get("/connections").await;
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == mon.as_str() && c["plugin"] == "core.custom"),
        "{listed}"
    );

    // Its action passes on to the router, through a target held in a
    // variable and constrained to the template; the bare router doesn't pass
    // the constraint.
    let flow = create(
        &server,
        json!({
            "name": "Take", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [
                { "id": "hold", "kind": "set", "path": "vars.mon", "value": format!("({{conn: '{mon}'}})") },
                {
                    "id": "take", "kind": "action",
                    "target": { "ref": { "root": "vars", "path": ["mon"] } },
                    "constraint": { "template": template },
                    "action": "route", "params": { "input": 5 },
                },
            ],
        }),
    )
    .await;
    let run = start(&server, &flow).await;
    let info = finished(&server, &run).await;
    assert_eq!(info["status"], "ok", "{info}");
    server
        .eventually(WAIT, "the router to follow", || async {
            (server.value("vh.outputs[2].source").await == Some(json!(5))).then_some(())
        })
        .await;
    server
        .eventually(WAIT, "monA.source to follow", || async {
            (server.value("monA.source").await == Some(json!(5))).then_some(())
        })
        .await;
    let journal = server.get("/journal?from=1&limit=2000").await;
    let entries = journal.as_array().unwrap();
    let to_router = entries
        .iter()
        .find(|e| e["kind"] == "action.requested" && e["data"]["conn"] == vh.as_str())
        .unwrap_or_else(|| panic!("no request to the router: {journal}"));
    assert_eq!(
        to_router["data"]["params"],
        json!({ "output": 2, "input": 5 })
    );
    assert_eq!(
        to_router["instance"][0]["instance"],
        mon.as_str(),
        "{to_router}"
    );
    let why = server
        .get(&format!("/journal/{}/why", to_router["seq"]))
        .await;
    assert!(
        why.as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "action.requested" && e["data"]["conn"] == mon.as_str()),
        "{why}"
    );

    let bare = create(
        &server,
        json!({
            "name": "Bare", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [
                { "id": "hold", "kind": "set", "path": "vars.bare", "value": format!("({{conn: '{vh}'}})") },
                {
                    "id": "take", "kind": "action",
                    "target": { "ref": { "root": "vars", "path": ["bare"] } },
                    "constraint": { "template": template },
                    "action": "route", "params": { "input": 6 },
                },
            ],
        }),
    )
    .await;
    let run = start(&server, &bare).await;
    let info = finished(&server, &run).await;
    assert_eq!(info["status"], "failed", "{info}");
    assert!(info.to_string().contains("no_target"), "{info}");

    // Saving checks it: an alias that's taken, an action that `forward`s
    // rather than running a flow (composition spec §11.17), a change that
    // breaks the instance, and a template with instances stays.
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({ "name": "Dup", "alias": "vh" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let mut forwards = monitor.clone();
    forwards["actions"]["route"] = json!({
        "params": { "type": "object" },
        "forward": { "target": { "ref": { "scope": "params", "path": ["hub"] } }, "action": "route" },
    });
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), forwards)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["code"], "invalid", "{body}");
    assert!(body.to_string().contains("forward"), "{body}");
    let mut breaks = monitor.clone();
    breaks["params"]["iso"] = json!({ "type": "integer", "required": true });
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), breaks)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(
        body.to_string().contains("Mon A"),
        "the change breaks the instance: {body}"
    );
    assert_eq!(
        server
            .delete(&format!("/custom-connections/{template}"))
            .await,
        StatusCode::CONFLICT
    );
    server.stop().await;
}

/// composition spec §6.2: in simulate mode the gate suppresses a live
/// device's action. A custom connection action that passes on to it fails its run
/// with `suppressed`, and the custom connection action itself succeeds with no
/// result, so the flow that called it carries on.
#[tokio::test(flavor = "multi_thread")]
async fn a_suppressed_step_leaves_the_custom_connection_action_ok() {
    let server = Server::start();
    let (status, conn) = server
        .post(
            "/connections",
            json!({ "plugin": "io.covalence.videohub", "alias": "vh", "mode": "live",
                    "config": { "host": "127.0.0.1", "port": 1 } }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{conn}");
    let vh = conn["id"].as_str().unwrap().to_owned();
    server.app.core().set_simulate(true);
    let mut monitor = json!({
        "name": "Monitor", "alias": "monitor",
        "params": {
            "hub": { "kind": "target", "constraint": { "plugin": "io.covalence.videohub" }, "required": true },
            "output": { "type": "integer", "default": 1 },
        },
    });
    let (status, body) = server.post("/custom-connections", monitor.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let template = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let pass = route_on(&server, &template).await;
    monitor["actions"] = json!({ "route": route_action(&pass) });
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), monitor)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({ "name": "Mon A", "alias": "monA", "template": template, "params": { "hub": { "conn": vh } } }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mon = body["customConnection"]["id"].as_str().unwrap().to_owned();

    let take = create(
        &server,
        json!({
            "name": "Take", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [
                { "id": "take", "kind": "action", "target": { "conn": mon }, "action": "route", "params": { "input": 5 } },
                { "id": "after", "kind": "set", "path": "vars.after", "value": "true" },
            ],
        }),
    )
    .await;
    let run = start(&server, &take).await;
    let info = finished(&server, &run).await;
    assert_eq!(info["status"], "ok", "{info}");
    assert_eq!(server.value("vars.after").await, Some(json!(true)));
    let runs = server.get(&format!("/runs?flow={pass}@{mon}")).await;
    let passed = &runs.as_array().unwrap()[0];
    assert_eq!(passed["status"], "failed", "{runs}");
    assert_eq!(passed["error"]["code"], "suppressed", "{runs}");
    server.stop().await;
}

/// composition spec §6.2: a custom connection action that runs a flow the custom connection
/// owns, per instance with that instance's params, the action's params as
/// `input` and the flow's outputs as the result; `why` walks from the
/// router's action through the run to the custom connection's action. A flow that
/// can't carry the action out is `badAction`.
#[tokio::test(flavor = "multi_thread")]
async fn a_custom_connection_action_runs_a_flow_it_owns() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let monitor = json!({
        "name": "Monitor", "alias": "monitor",
        "params": {
            "hub": { "kind": "target", "constraint": { "plugin": "io.covalence.videohub" }, "required": true },
            "output": { "type": "integer", "required": true },
        },
    });
    let (status, body) = server.post("/custom-connections", monitor.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let template = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let take = create(
        &server,
        json!({
            "name": "Take live", "enabled": true, "concurrency": "queue", "owner": template,
            "triggers": [{ "kind": "action" }],
            "inputs": { "input": { "type": "integer", "required": true } },
            "outputs": { "routed": { "type": "string" } },
            "body": [
                {
                    "id": "route", "kind": "action",
                    "target": { "ref": { "scope": "params", "path": ["hub"] } },
                    "constraint": { "plugin": "io.covalence.videohub" },
                    "action": "route",
                    "params": { "output": { "expr": "params.output" }, "input": { "expr": "input.input" } },
                },
                { "id": "seen", "kind": "set", "path": "vars.trigger", "value": "[trigger.kind, trigger.conn, typeof trigger.call]" },
                { "id": "done", "kind": "stop", "outputs": { "routed": { "expr": "`${input.input} → ${params.output}`" } } },
            ],
        }),
    )
    .await;
    let take_id = take["id"].as_str().unwrap().to_owned();

    // A flow that can't carry the action out is refused.
    let mut bad = monitor.clone();
    bad["actions"] = json!({ "takeLive": {
        "params": { "type": "object", "properties": { "input": { "type": "integer" }, "speed": { "type": "number" } }, "required": ["input"] },
        "result": { "type": "object", "properties": { "routed": { "type": "string" } } },
        "flow": take_id,
    } });
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), bad)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body.to_string().contains("badAction"), "{body}");

    let mut good = monitor.clone();
    good["actions"] = json!({ "takeLive": {
        "params": { "type": "object", "properties": { "input": { "type": "integer" } }, "required": ["input"] },
        "result": { "type": "object", "properties": { "routed": { "type": "string" } } },
        "flow": take_id,
    } });
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), good)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({ "name": "Mon B", "alias": "monB", "template": template, "params": { "hub": { "conn": vh }, "output": 3 } }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mon = body["customConnection"]["id"].as_str().unwrap().to_owned();

    // A flow invokes the instance's action, and gets the run's outputs.
    let go = create(
        &server,
        json!({
            "name": "Go", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [
                { "id": "take", "kind": "action", "target": { "conn": mon }, "action": "takeLive", "params": { "input": 7 } },
                { "id": "note", "kind": "set", "path": "vars.routed", "value": "steps.take.result.routed" },
            ],
        }),
    )
    .await;
    let run = start(&server, &go).await;
    let info = finished(&server, &run).await;
    assert_eq!(info["status"], "ok", "{info}");
    assert_eq!(server.value("vars.routed").await, Some(json!("7 → 3")));
    assert_eq!(
        server.value("vars.trigger").await,
        Some(json!(["action", mon, "string"]))
    );
    server
        .eventually(WAIT, "the router to follow", || async {
            (server.value("vh.outputs[3].source").await == Some(json!(7))).then_some(())
        })
        .await;

    // The run is the instance's, and the router's request is caused by it,
    // which the custom connection's request caused.
    let journal = server.get("/journal?from=1&limit=3000").await;
    let entries = journal.as_array().unwrap();
    let by_seq = |seq: u64| entries.iter().find(|e| e["seq"] == seq).unwrap();
    let to_router = entries
        .iter()
        .find(|e| e["kind"] == "action.requested" && e["data"]["conn"] == vh.as_str())
        .unwrap_or_else(|| panic!("no request to the router: {journal}"));
    assert_eq!(
        to_router["instance"][0]["instance"],
        mon.as_str(),
        "{to_router}"
    );
    let mut at = to_router.clone();
    let mut kinds = Vec::new();
    while let Some(cause) = at["cause"].as_u64() {
        at = by_seq(cause).clone();
        kinds.push(at["kind"].as_str().unwrap().to_owned());
        if at["kind"] == "action.requested" && at["data"]["conn"] == mon.as_str() {
            break;
        }
    }
    assert_eq!(
        kinds.last().map(String::as_str),
        Some("action.requested"),
        "{kinds:?}"
    );
    assert!(kinds.iter().any(|k| k == "run.started"), "{kinds:?}");
    let runs = server.get(&format!("/runs?flow={take_id}@{mon}")).await;
    assert!(!runs.as_array().unwrap().is_empty(), "{runs}");
    server.stop().await;
}

/// composition spec §6.3, §6.5: a custom connection re-emits the router's
/// `routeChanged` as its own `changed` when it's its output, with the new
/// input as payload and `cause` → the router's event, and one trigger on
/// `{target: {template}}` hears every instance.
#[tokio::test(flavor = "multi_thread")]
async fn a_custom_connection_reemits_events_and_a_template_source_hears_every_instance() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({
                "name": "Monitor", "alias": "monitor",
                "params": {
                    "hub": { "kind": "target", "constraint": { "plugin": "io.covalence.videohub" }, "required": true },
                    "output": { "type": "integer", "required": true },
                },
                "events": { "changed": {
                    "from": { "target": { "expr": "params.hub" } },
                    "event": "routeChanged",
                    "filter": "trigger.payload.output == params.output",
                    "payload": { "expr": "({ input: trigger.payload.input })" },
                } },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let template = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let mut ids = Vec::new();
    for (alias, output) in [("monA", 2), ("monB", 3)] {
        let (status, body) = server
            .post(
                "/custom-connections",
                json!({ "name": alias, "alias": alias, "template": template, "params": { "hub": { "conn": vh }, "output": output } }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        ids.push(body["customConnection"]["id"].as_str().unwrap().to_owned());
    }
    create(
        &server,
        json!({
            "name": "Hear", "enabled": true, "concurrency": "queue",
            "triggers": [{ "kind": "event", "from": { "target": { "template": template } }, "event": "changed" }],
            "body": [{ "id": "note", "kind": "set", "path": "vars.heard", "value": "[trigger.source.conn, trigger.payload.input]" }],
        }),
    )
    .await;
    let go = create(
        &server,
        json!({
            "name": "Route", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [route("r", &vh, 2, 6)],
        }),
    )
    .await;
    let run = start(&server, &go).await;
    assert_eq!(finished(&server, &run).await["status"], "ok");
    server
        .eventually(WAIT, "monA's changed", || async {
            (server.value("vars.heard").await == Some(json!([ids[0], 6]))).then_some(())
        })
        .await;

    // Only monA's output changed, and its event is caused by the router's.
    let journal = server.get("/journal?from=1&limit=3000").await;
    let entries = journal.as_array().unwrap();
    let changed: Vec<&Value> = entries
        .iter()
        .filter(|e| e["kind"] == "event" && e["data"]["event"] == "changed")
        .collect();
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(changed[0]["data"]["conn"], ids[0].as_str());
    let cause = changed[0]["cause"].as_u64().unwrap();
    let source = entries.iter().find(|e| e["seq"] == cause).unwrap();
    assert_eq!(source["data"]["event"], "routeChanged");
    assert_eq!(source["data"]["conn"], vh.as_str());
    server.stop().await;
}

/// composition spec §6.4: a "Monitors" custom connection instance with `forEach`
/// over a list in `vars`. Each item is a connection at
/// `mons.items[<key>]`, accepted by `{template}`, with its own state and
/// actions. Adding an item adds a connection, journaled `instance.added`;
/// removing one ends it, and its owned flow's active run is cancelled with
/// `removed`.
#[tokio::test(flavor = "multi_thread")]
async fn a_custom_connection_with_for_each_is_a_connection_per_item() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let monitor = json!({
        "name": "Monitor", "alias": "monitor",
        "params": {
            "hub": { "kind": "target", "constraint": { "plugin": "io.covalence.videohub" }, "required": true },
            "output": { "type": "integer", "required": true },
        },
        "state": { "source": { "value": { "expr": "target(params.hub).outputs[params.output].source" } } },
    });
    let (status, body) = server.post("/custom-connections", monitor.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let template = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let hold = create(
        &server,
        json!({
            "name": "Hold", "enabled": true, "concurrency": "queue", "owner": template,
            "triggers": [{ "kind": "action" }],
            "body": [{ "id": "wait", "kind": "wait", "for": "30s" }],
        }),
    )
    .await;
    let mut with_actions = monitor.clone();
    with_actions["actions"] = json!({
        "hold": { "params": { "type": "object" }, "flow": hold["id"] },
        "route": route_action(&route_on(&server, &template).await),
    });
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), with_actions)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let set = |list: Value| {
        json!({
            "name": format!("Set {}", list.as_array().unwrap().len()), "enabled": true, "concurrency": "ignore",
            "triggers": [{ "kind": "api" }],
            "body": [{ "id": "s", "kind": "set", "path": "vars.monitors", "value": format!("({list})") }],
        })
    };
    let two = create(
        &server,
        set(json!([{ "name": "A", "output": 1 }, { "name": "B", "output": 2 }])),
    )
    .await;
    let run = start(&server, &two).await;
    assert_eq!(finished(&server, &run).await["status"], "ok");
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({
                "name": "Monitors", "alias": "mons", "template": template,
                "forEach": { "items": { "ref": { "root": "vars", "path": ["monitors"] } }, "key": "item.name" },
                "params": { "hub": { "conn": vh }, "output": { "expr": "item.output" } },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mons = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let item = |key: &str| format!("{mons}[\"{key}\"]");

    // Each item has its state under the instance's, and is a connection.
    let source = server.value("vh.outputs[2].source").await;
    server
        .eventually(WAIT, "mons.items.B.source", || async {
            (server.value("mons.items.B.source").await == source).then_some(())
        })
        .await;
    let listed = server.get("/connections").await;
    let b = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == item("B").as_str())
        .unwrap_or_else(|| panic!("item B isn't listed: {listed}"));
    assert_eq!(b["alias"], "mons.items[\"B\"]");
    assert_eq!(b["item"], json!({ "instance": mons, "key": "B" }));
    let out = server
        .post(
            "/expressions/evaluate",
            json!({ "source": format!("[target('{}').source === mons.items.B.source, target('{}').connected]", item("B"), item("B")) }),
        )
        .await
        .1;
    assert_eq!(out["value"], json!([true, true]), "{out}");

    // An item's action, through a target held in state and constrained to the template.
    let route = create(
        &server,
        json!({
            "name": "Route A", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [
                { "id": "pick", "kind": "set", "path": "vars.mon", "value": format!("({{conn: {:?}}})", item("A")) },
                {
                    "id": "take", "kind": "action", "target": { "ref": { "root": "vars", "path": ["mon"] } },
                    "constraint": { "template": template }, "action": "route", "params": { "input": 4 },
                },
            ],
        }),
    )
    .await;
    let run = start(&server, &route).await;
    assert_eq!(finished(&server, &run).await["status"], "ok");
    server
        .eventually(WAIT, "item A's output to follow", || async {
            (server.value("vh.outputs[1].source").await == Some(json!(4))).then_some(())
        })
        .await;

    // Item B's owned flow is running when B leaves the list.
    let busy = create(
        &server,
        json!({
            "name": "Hold B", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [{ "id": "hold", "kind": "action", "target": { "conn": item("B") }, "action": "hold", "params": {} }],
        }),
    )
    .await;
    let caller = start(&server, &busy).await;
    let slot = format!("{}@{}", hold["id"].as_str().unwrap(), item("B"));
    let runs_of = |all: &Value| -> Vec<Value> {
        all.as_array()
            .unwrap()
            .iter()
            .filter(|r| r["flow"] == slot.as_str())
            .cloned()
            .collect()
    };
    server
        .eventually(WAIT, "B's hold to start", || async {
            let all = server.get("/runs").await;
            (!runs_of(&all).is_empty()).then_some(())
        })
        .await;
    let one = create(&server, set(json!([{ "name": "A", "output": 1 }]))).await;
    let run = start(&server, &one).await;
    assert_eq!(finished(&server, &run).await["status"], "ok");
    let held = server
        .eventually(WAIT, "B's hold to be cancelled", || async {
            let all = server.get("/runs").await;
            runs_of(&all)
                .into_iter()
                .find(|r| r["status"] == "cancelled")
        })
        .await;
    assert_eq!(held["error"]["code"], "removed", "{held}");
    assert_ne!(finished(&server, &caller).await["status"], "ok");
    let journal = server
        .get(&format!("/journal?from=1&limit=3000&instance={mons}"))
        .await;
    let kinds: Vec<(&str, &Value)> = journal
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"].as_str().unwrap().starts_with("instance."))
        .map(|e| (e["kind"].as_str().unwrap(), &e["instance"][0]["key"]))
        .collect();
    assert!(
        kinds.contains(&("instance.added", &json!("A"))),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&("instance.removed", &json!("B"))),
        "{kinds:?}"
    );
    let listed = server.get("/connections").await;
    assert!(
        !listed
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == item("B").as_str()),
        "B is gone: {listed}"
    );
    server.stop().await;
}

/// composition spec §6.4: a custom connection with `forEach` over targets is a
/// connection per plugin connection the selector picks, keyed by its ID,
/// and one more when a connection is added. It never picks custom connections.
#[tokio::test(flavor = "multi_thread")]
async fn a_custom_connection_over_targets_is_one_per_connection() {
    let server = Server::start();
    let vh1 = videohub(&server, "vh1").await;
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({
                "name": "Monitor", "alias": "monitor",
                "params": {
                    "hub": { "kind": "target", "constraint": { "plugin": "io.covalence.videohub" }, "required": true },
                    "output": { "type": "integer", "required": true },
                },
                "state": { "source": { "value": { "expr": "target(params.hub).outputs[params.output].source" } } },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let template = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let every = |alias: &str, targets: Value| {
        json!({
            "name": alias, "alias": alias, "template": template,
            "forEach": { "targets": targets },
            "params": { "hub": { "ref": { "scope": "item", "path": [] } }, "output": 1 },
        })
    };
    let (status, body) = server
        .post(
            "/custom-connections",
            every("hubs", json!({ "plugin": "io.covalence.videohub" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let hubs = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let follows = |alias: &'static str, conn: String| {
        let server = &server;
        async move {
            let source = server.value(&format!("{alias}.outputs[1].source")).await;
            assert!(source.is_some());
            let path = format!("hubs.items[\"{conn}\"].source");
            server
                .eventually(WAIT, &path, || async {
                    (server.value(&path).await == source).then_some(())
                })
                .await;
        }
    };
    follows("vh1", vh1.clone()).await;
    let vh2 = videohub(&server, "vh2").await;
    follows("vh2", vh2.clone()).await;
    let listed = server.get("/connections").await;
    let item = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == format!("{hubs}[\"{vh2}\"]").as_str())
        .unwrap_or_else(|| panic!("vh2's item isn't listed: {listed}"));
    assert_eq!(item["item"], json!({ "instance": hubs, "key": vh2 }));

    // A list never picks what it makes (composition spec §6.4).
    for (targets, code) in [
        (json!({ "template": template }), "recursiveTemplate"),
        (json!({ "plugin": "core.custom" }), "unsupported"),
    ] {
        let (status, body) = server
            .post("/custom-connections", every("mons", targets))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["errors"][0]["code"], code, "{body}");
        assert_eq!(body["errors"][0]["path"], json!(["forEach", "targets"]));
    }
    let (status, body) = server
        .post("/custom-connections", every("mons", json!("nope")))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["code"], "unknownConnection", "{body}");
    server.stop().await;
}

/// composition spec §6.6: two custom connections whose actions pass on to each
/// other are stopped by the loop guard, and actions nest at most 16 deep.
#[tokio::test(flavor = "multi_thread")]
async fn custom_connection_actions_that_loop_or_nest_too_deep_are_stopped() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let custom_connection =
        |name: &str, actions: Value| json!({ "name": name, "alias": name, "actions": actions });
    let made = |body: Value| body["customConnection"]["id"].as_str().unwrap().to_owned();
    // A custom connection `name` whose `action` passes on to `then` on `to`.
    let passing = async |name: &str, action: &str, to: &str, then: &str, params: Value| {
        let (status, body) = server
            .post("/custom-connections", custom_connection(name, json!({})))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let id = made(body);
        let flow = server
            .pass_on(
                &id,
                name,
                json!({}),
                json!({ "target": { "conn": to }, "action": then, "params": params }),
            )
            .await;
        let actions = json!({ action: { "params": { "type": "object" }, "flow": flow } });
        let (status, body) = server
            .put(
                &format!("/custom-connections/{id}"),
                custom_connection(name, actions),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        (id, flow)
    };

    // ping → pong → ping. `ping` runs nothing until `pong` is there to pass on to.
    let (status, body) = server
        .post(
            "/custom-connections",
            custom_connection("pinger", json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let a = made(body);
    let mut ping = json!({
        "name": "pinger", "enabled": true, "concurrency": "queue", "owner": a,
        "triggers": [{ "kind": "action" }], "body": [],
    });
    let ping_id = create(&server, ping.clone()).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let pinger = custom_connection(
        "pinger",
        json!({ "ping": { "params": { "type": "object" }, "flow": ping_id } }),
    );
    let (status, body) = server
        .put(&format!("/custom-connections/{a}"), pinger)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (b, _) = passing("ponger", "pong", &a, "ping", json!({})).await;
    ping["body"] = json!([{ "id": "pass", "kind": "action", "target": { "conn": b }, "action": "pong", "params": {} }]);
    let (status, body) = server.put(&format!("/flows/{ping_id}"), ping).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let run_one = |name: &str, conn: &str, action: &str| {
        json!({
            "name": name, "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [{ "id": "go", "kind": "action", "target": { "conn": conn }, "action": action, "params": {} }],
        })
    };
    let ping = create(&server, run_one("Ping", &a, "ping")).await;
    let run = start(&server, &ping).await;
    let info = finished(&server, &run).await;
    assert_eq!(info["status"], "failed", "{info}");
    assert_eq!(info["error"]["code"], "loop", "{info}");

    // A chain of 17 custom connections, each passing on to the next, the last to the router.
    let mut next = (vh.clone(), "route".to_owned());
    let mut first = String::new();
    for i in (0..17).rev() {
        let params = if next.1 == "route" {
            json!({ "output": 1, "input": 3 })
        } else {
            json!({})
        };
        first = passing(&format!("link{i}"), "go", &next.0, &next.1, params)
            .await
            .0;
        next = (first.clone(), "go".to_owned());
    }
    let deep = create(&server, run_one("Deep", &first, "go")).await;
    let run = start(&server, &deep).await;
    let info = finished(&server, &run).await;
    assert_eq!(info["status"], "failed", "{info}");
    assert_eq!(info["error"]["code"], "tooDeep", "{info}");
    server.stop().await;
}

/// composition spec §5: Detach turns a custom connection instance and a `forEach`
/// custom connection into plain custom connections with no link back, with copies of the
/// template's owned flows; their state still follows the router.
#[tokio::test(flavor = "multi_thread")]
async fn detach_makes_plain_custom_connections() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({
                "name": "Monitor", "alias": "monitor",
                "params": {
                    "hub": { "kind": "target", "constraint": { "plugin": "io.covalence.videohub" }, "required": true },
                    "output": { "type": "integer", "required": true },
                },
                "state": { "source": { "value": { "expr": "target(params.hub).outputs[params.output].source" } } },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let template = body["customConnection"]["id"].as_str().unwrap().to_owned();
    create(
        &server,
        json!({
            "name": "Hold", "enabled": true, "concurrency": "queue", "owner": template,
            "triggers": [{ "kind": "action" }], "body": [{ "id": "wait", "kind": "wait", "for": "1s" }],
        }),
    )
    .await;
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({ "name": "Mon A", "alias": "monA", "template": template, "params": { "hub": { "conn": vh }, "output": 2 } }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mon = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let set = create(
        &server,
        json!({
            "name": "Set", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [{ "id": "s", "kind": "set", "path": "vars.monitors", "value": "([{ name: 'A', output: 1 }, { name: 'B', output: 3 }])" }],
        }),
    )
    .await;
    let run = start(&server, &set).await;
    assert_eq!(finished(&server, &run).await["status"], "ok");
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({
                "name": "Monitors", "alias": "mons", "template": template,
                "forEach": { "items": { "ref": { "root": "vars", "path": ["monitors"] } }, "key": "item.name" },
                "params": { "hub": { "conn": vh }, "output": { "expr": "item.output" } },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mons = body["customConnection"]["id"].as_str().unwrap().to_owned();
    server
        .eventually(WAIT, "mons.items.B.source", || {
            server.value("mons.items.B.source")
        })
        .await;

    // The instance keeps its ID and alias, with its own state and a copy of the flow.
    let (status, body) = server
        .post(&format!("/custom-connections/{mon}/detach"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let plain = server.get(&format!("/custom-connections/{mon}")).await;
    assert!(plain.get("template").is_none(), "{plain}");
    assert_eq!(plain["alias"], "monA");
    assert_eq!(plain["params"]["output"]["default"], 2);
    assert_eq!(body["flows"][0]["owner"], mon.as_str());
    let source = server.value("vh.outputs[2].source").await;
    server
        .eventually(WAIT, "monA.source", || async {
            (server.value("monA.source").await == source).then_some(())
        })
        .await;

    // The `forEach` instance becomes a custom connection per item, and goes.
    let (status, body) = server
        .post(&format!("/custom-connections/{mons}/detach"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let aliases: Vec<&str> = body["customConnections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["alias"].as_str().unwrap())
        .collect();
    assert_eq!(aliases, ["mons_A", "mons_B"]);
    let source = server.value("vh.outputs[3].source").await;
    server
        .eventually(WAIT, "mons_B.source", || async {
            (server.value("mons_B.source").await == source).then_some(())
        })
        .await;
    let (status, _) = server
        .call(Method::GET, &format!("/custom-connections/{mons}"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        server
            .delete(&format!("/custom-connections/{template}"))
            .await
            .is_success()
    );
    server.stop().await;
}

/// composition spec §6.1: a custom connection's state is keyed by dotted
/// path, each leaf a cell. A computed leaf reads a writable one through
/// `state` and drives the router with a sink; only a flow the custom
/// connection owns sets the writable leaf, with `set` on `state.<path>`,
/// and anything else is `readOnly`.
#[tokio::test(flavor = "multi_thread")]
async fn a_custom_connections_state_is_cells_and_its_own_flows_set_it() {
    let server = Server::start();
    let vh = videohub(&server, "vh").await;
    let mut monitor = json!({
        "name": "Monitor", "alias": "monitor",
        "params": {
            "hub": { "kind": "target", "constraint": { "plugin": "io.covalence.videohub" }, "required": true },
            "output": { "type": "integer", "required": true },
        },
        "state": {
            "route.source": { "value": { "expr": "target(params.hub).outputs[params.output].source" } },
            "route.wanted": { "schema": { "type": "integer" }, "initial": 1 },
            "route.follow": {
                "value": { "expr": "state.route.wanted" },
                "to": [{ "action": {
                    "target": { "expr": "params.hub" },
                    "constraint": { "plugin": "io.covalence.videohub" },
                    "action": "route", "param": "input",
                    "params": { "output": { "expr": "params.output" } },
                } }],
            },
        },
    });
    let (status, body) = server.post("/custom-connections", monitor.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let template = body["customConnection"]["id"].as_str().unwrap().to_owned();

    // The flow it owns sets its writable leaf from the action's input.
    let (status, body) = server
        .post(
            "/flows",
            json!({
                "name": "Pick", "enabled": true, "concurrency": "queue", "owner": template,
                "triggers": [{ "kind": "action" }],
                "inputs": { "input": { "type": "integer", "required": true } },
                "body": [{ "id": "want", "kind": "set", "path": "state.route.wanted", "value": "input.input" }],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let pick = body["flow"]["id"].as_str().unwrap().to_owned();
    monitor["actions"] = json!({ "pick": route_action(&pick) });
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), monitor.clone())
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = server
        .post(
            "/custom-connections",
            json!({
                "name": "Mon A", "alias": "monA", "template": template,
                "params": { "hub": { "conn": vh }, "output": 2 },
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mon = body["customConnection"]["id"].as_str().unwrap().to_owned();
    let at = async |path: &str, want: Value| {
        server
            .eventually(WAIT, path, || async {
                (server.value(path).await == Some(want.clone())).then_some(())
            })
            .await
    };
    at("monA.route.wanted", json!(1)).await;
    at("monA.route.follow", json!(1)).await;

    // Its action runs the owned flow, which sets the leaf; the computed
    // leaf follows, and its sink routes the router's output 2.
    let flow = create(
        &server,
        json!({
            "name": "Ask", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [{ "id": "ask", "kind": "action", "target": { "conn": mon }, "action": "pick", "params": { "input": 7 } }],
        }),
    )
    .await;
    let info = finished(&server, &start(&server, &flow).await).await;
    assert_eq!(info["status"], "ok", "{info}");
    at("monA.route.wanted", json!(7)).await;
    at("monA.route.follow", json!(7)).await;
    at("vh.outputs[2].source", json!(7)).await;
    at("monA.route.source", json!(7)).await;

    // Nothing else sets it.
    let setting = |path: &str| {
        json!({
            "name": "Meddle", "enabled": true, "concurrency": "ignore", "triggers": [{ "kind": "api" }],
            "body": [{ "id": "set", "kind": "set", "path": path, "value": "3" }],
        })
    };
    let (status, body) = server.post("/flows", setting("monA.route.wanted")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["code"], "readOnly", "{body}");
    let (status, body) = server.post("/flows", setting("state.route.wanted")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["code"], "notInScope", "{body}");
    for (path, code) in [
        ("state.route.source", "readOnly"),
        ("state.route.nope", "badPath"),
    ] {
        let mut owned = setting(path);
        owned["owner"] = json!(template);
        let (status, body) = server.post("/flows", owned).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {body}");
        assert_eq!(body["errors"][0]["code"], code, "{path}: {body}");
    }

    // An edit keeps a value that still fits, and resets one that doesn't.
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), monitor.clone())
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    at("monA.route.wanted", json!(7)).await;
    monitor["state"]["route.wanted"] = json!({ "schema": { "type": "string" }, "initial": "none" });
    let (status, body) = server
        .put(&format!("/custom-connections/{template}"), monitor.clone())
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    at("monA.route.wanted", json!("none")).await;

    // State in the shape before cells, under what else is at the home, or
    // inside another leaf, is refused.
    for (state, code) in [
        (json!({ "route": { "source": { "expr": "1" } } }), "invalid"),
        (json!({ "route": { "expr": "1" } }), "invalid"),
        (json!({ "params.x": { "value": 1 } }), "invalid"),
        (json!({ "flows": { "value": 1 } }), "invalid"),
        (
            json!({ "a": { "value": 1 }, "a.b": { "value": 2 } }),
            "invalid",
        ),
        (
            json!({ "a": { "initial": 1, "to": [] , "schema": { "type": "string" } } }),
            "badValue",
        ),
    ] {
        let mut bad = monitor.clone();
        bad["state"] = state.clone();
        bad["actions"] = json!({});
        let (status, body) = server
            .put(&format!("/custom-connections/{template}"), bad)
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{state}: {body}");
        assert_eq!(body["errors"][0]["code"], code, "{state}: {body}");
    }
    server.stop().await;
}
