//! Parsing of the exact JSON the Java plugin sends (and the daemon's replies).

use crate::protocol::{CommandKind, DaemonMsg, PluginMsg};
use vibemap_markers::{MarkerOp, WeatherState};

fn parse(s: &str) -> PluginMsg {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("failed to parse {s}: {e}"))
}

#[test]
fn hello_full() {
    let msg = parse(
        r#"{"t":"hello","protocol":1,"plugin_version":"1.0.0","out_dir":"C:/vm/out",
            "web":{"bind":"127.0.0.1","port":8100,"mode":"both"},
            "palette_path":"C:/vm/palette.json",
            "worlds":[{"name":"world","dimension":"minecraft:overworld","region_dir":"C:/srv/world/dimensions/minecraft/overworld/region","min_y":-64,"height":384,"spawn":[0,64,0]}],
            "ui":{"title":"Survival","theme":"dark"},
            "render_threads":4}"#,
    );
    match msg {
        PluginMsg::Hello { protocol, plugin_version, out_dir, web, palette_path, worlds, ui, render_threads, paused } => {
            assert!(!paused, "paused defaults to false");
            assert_eq!(protocol, 1);
            assert_eq!(plugin_version, "1.0.0");
            assert_eq!(out_dir, "C:/vm/out");
            assert_eq!(web.bind, "127.0.0.1");
            assert_eq!(web.port, 8100);
            assert_eq!(web.mode, "both");
            assert_eq!(palette_path.as_deref(), Some("C:/vm/palette.json"));
            assert_eq!(worlds.len(), 1);
            assert_eq!(worlds[0].name, "world");
            assert_eq!(worlds[0].min_y, -64);
            assert_eq!(worlds[0].height, 384);
            assert_eq!(worlds[0].spawn, [0, 64, 0]);
            assert_eq!(ui["title"], "Survival");
            assert_eq!(render_threads, Some(4));
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn hello_defaults_for_optional_fields() {
    let msg = parse(
        r#"{"t":"hello","protocol":1,"plugin_version":"1.0.0","out_dir":"o",
            "web":{"bind":"0.0.0.0","port":8100,"mode":"server"},"palette_path":null,"worlds":[]}"#,
    );
    match msg {
        PluginMsg::Hello { palette_path, worlds, ui, render_threads, .. } => {
            assert!(palette_path.is_none());
            assert!(worlds.is_empty());
            assert!(ui.is_null());
            assert!(render_threads.is_none());
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn dirty_saved_shutdown() {
    match parse(r#"{"t":"dirty","world":"world","chunks":[[1,2],[-3,4]]}"#) {
        PluginMsg::Dirty { world, chunks } => {
            assert_eq!(world, "world");
            assert_eq!(chunks, vec![[1, 2], [-3, 4]]);
        }
        other => panic!("wrong variant: {other:?}"),
    }
    match parse(r#"{"t":"saved","world":"world"}"#) {
        PluginMsg::Saved { world } => assert_eq!(world, "world"),
        other => panic!("wrong variant: {other:?}"),
    }
    assert!(matches!(parse(r#"{"t":"shutdown"}"#), PluginMsg::Shutdown));
}

#[test]
fn players() {
    let msg = parse(
        r#"{"t":"players","players":[{"uuid":"8c1f0000-0000-4000-8000-000000000001","name":"Steve","world":"world",
            "x":12.5,"y":64.0,"z":-7.25,"yaw":90.0,"health":18.0,"armor":10.0}]}"#,
    );
    match msg {
        PluginMsg::Players { players } => {
            assert_eq!(players.len(), 1);
            assert_eq!(players[0].name, "Steve");
            assert_eq!(players[0].z, -7.25);
            assert_eq!(players[0].armor, 10.0);
        }
        other => panic!("wrong variant: {other:?}"),
    }
    // health and armor default to zero when omitted.
    match parse(r#"{"t":"players","players":[{"uuid":"u","name":"A","world":"w","x":0,"y":0,"z":0,"yaw":0}]}"#) {
        PluginMsg::Players { players } => assert_eq!(players[0].health, 0.0),
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn world_info() {
    match parse(r#"{"t":"world_info","world":"world","time":6000,"weather":"thunder"}"#) {
        PluginMsg::WorldInfo { world, time, weather } => {
            assert_eq!(world, "world");
            assert_eq!(time, 6000);
            assert_eq!(weather, WeatherState::Thunder);
        }
        other => panic!("wrong variant: {other:?}"),
    }
    assert!(serde_json::from_str::<PluginMsg>(r#"{"t":"world_info","world":"w","time":1,"weather":"snow"}"#).is_err());
}

#[test]
fn markers_ops() {
    match parse(
        r#"{"t":"markers","ops":[
            {"op":"remove_marker","layer":"homes","id":"h1"},
            {"op":"remove_owner","owner":"plugin-a"}
        ]}"#,
    ) {
        PluginMsg::Markers { ops } => {
            assert_eq!(ops.len(), 2);
            assert!(matches!(&ops[0], MarkerOp::RemoveMarker { layer, id } if layer == "homes" && id == "h1"));
            assert!(matches!(&ops[1], MarkerOp::RemoveOwner { owner } if owner == "plugin-a"));
        }
        other => panic!("wrong variant: {other:?}"),
    }
    match parse(r#"{"t":"markers","ops":[]}"#) {
        PluginMsg::Markers { ops } => assert!(ops.is_empty()),
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn commands() {
    match parse(r#"{"t":"command","id":7,"cmd":"render_full","args":{"world":"world"}}"#) {
        PluginMsg::Command { id, cmd, args } => {
            assert_eq!(id, 7);
            assert_eq!(cmd, CommandKind::RenderFull);
            assert_eq!(args["world"], "world");
        }
        other => panic!("wrong variant: {other:?}"),
    }
    match parse(r#"{"t":"command","id":8,"cmd":"render_radius","args":{"world":"world","radius":256,"x":0,"z":-512}}"#) {
        PluginMsg::Command { cmd, args, .. } => {
            assert_eq!(cmd, CommandKind::RenderRadius);
            assert_eq!(args["radius"], 256);
        }
        other => panic!("wrong variant: {other:?}"),
    }
    for (name, kind) in [
        ("pause", CommandKind::Pause),
        ("resume", CommandKind::Resume),
        ("status", CommandKind::Status),
        ("editor_link", CommandKind::EditorLink),
    ] {
        let s = format!(r#"{{"t":"command","id":1,"cmd":"{name}"}}"#);
        match parse(&s) {
            PluginMsg::Command { cmd, args, .. } => {
                assert_eq!(cmd, kind);
                assert!(args.is_null());
            }
            other => panic!("wrong variant: {other:?}"),
        }
    }
}

#[test]
fn editor_link_command_carries_player_and_uuid() {
    match parse(
        r#"{"t":"command","id":9,"cmd":"editor_link","args":{"player":"Alex","uuid":"8c1f0000-0000-4000-8000-000000000001"}}"#,
    ) {
        PluginMsg::Command { id, cmd, args } => {
            assert_eq!(id, 9);
            assert_eq!(cmd, CommandKind::EditorLink);
            assert_eq!(args["player"], "Alex");
            assert_eq!(args["uuid"], "8c1f0000-0000-4000-8000-000000000001");
        }
        other => panic!("wrong variant: {other:?}"),
    }
    let v = serde_json::to_value(CommandKind::EditorLink).unwrap();
    assert_eq!(v, "editor_link");
}

#[test]
fn hello_web_public_url_is_optional() {
    match parse(
        r#"{"t":"hello","protocol":1,"plugin_version":"1.0.0","out_dir":"o",
            "web":{"bind":"0.0.0.0","port":8100,"mode":"both","public_url":"https://map.example.net/"},
            "palette_path":null,"worlds":[]}"#,
    ) {
        PluginMsg::Hello { web, .. } => assert_eq!(web.public_url.as_deref(), Some("https://map.example.net/")),
        other => panic!("wrong variant: {other:?}"),
    }
    match parse(
        r#"{"t":"hello","protocol":1,"plugin_version":"1.0.0","out_dir":"o",
            "web":{"bind":"0.0.0.0","port":8100,"mode":"server"},"palette_path":null,"worlds":[]}"#,
    ) {
        PluginMsg::Hello { web, .. } => assert!(web.public_url.is_none()),
        other => panic!("wrong variant: {other:?}"),
    }
    match parse(
        r#"{"t":"hello","protocol":1,"plugin_version":"1.0.0","out_dir":"o",
            "web":{"bind":"0.0.0.0","port":8100,"mode":"server","public_url":null},"palette_path":null,"worlds":[]}"#,
    ) {
        PluginMsg::Hello { web, .. } => assert!(web.public_url.is_none()),
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn rejects_unknown_type_and_command() {
    assert!(serde_json::from_str::<PluginMsg>(r#"{"t":"explode"}"#).is_err());
    assert!(serde_json::from_str::<PluginMsg>(r#"{"t":"command","id":1,"cmd":"format_disk"}"#).is_err());
    assert!(serde_json::from_str::<PluginMsg>(r#"{"no":"tag"}"#).is_err());
}

#[test]
fn daemon_messages_serialise_with_tag() {
    let v = serde_json::to_value(DaemonMsg::Ready {
        protocol: 1,
        version: "0.1.0".into(),
        url: "http://127.0.0.1:8100/".into(),
    })
    .unwrap();
    assert_eq!(v["t"], "ready");
    assert_eq!(v["url"], "http://127.0.0.1:8100/");

    let v = serde_json::to_value(DaemonMsg::Progress { world: "w".into(), done: 1, total: 4, rate: 2.5, job: None }).unwrap();
    assert_eq!(v["t"], "progress");
    assert_eq!(v["total"], 4);
    assert!(v.get("job").is_none(), "routine passes carry no job");

    let v = serde_json::to_value(DaemonMsg::Progress { world: "w".into(), done: 2, total: 4, rate: 1.0, job: Some(7) }).unwrap();
    assert_eq!(v["job"], 7);

    let v = serde_json::to_value(DaemonMsg::RenderDone {
        job: 7, world: "w".into(), regions: 12, rendered: 10, chunks: 9000, secs: 3.5, cancelled: false, error: None,
    })
    .unwrap();
    assert_eq!(v["t"], "render_done");
    assert_eq!(v["job"], 7);
    assert_eq!(v["chunks"], 9000);
    assert!(v.get("error").is_none());

    let v = serde_json::to_value(DaemonMsg::Reply { id: 3, ok: false, message: "nope".into() }).unwrap();
    assert_eq!(v["t"], "reply");
    assert_eq!(v["ok"], false);

    let v = serde_json::to_value(DaemonMsg::Log { level: "warn".into(), msg: "m".into() }).unwrap();
    assert_eq!(v["t"], "log");
    assert_eq!(v["level"], "warn");
}

#[test]
fn ui_message_and_paused_hello() {
    let msg: PluginMsg = serde_json::from_str(r##"{"t":"ui","ui":{"title":"Skyblock","accent":"#ff8800"}}"##).unwrap();
    match msg {
        PluginMsg::Ui { ui } => {
            assert_eq!(ui["title"], "Skyblock");
            assert_eq!(ui["accent"], "#ff8800");
        }
        other => panic!("expected ui, got {other:?}"),
    }
    let msg: PluginMsg = serde_json::from_str(
        r#"{"t":"hello","protocol":1,"plugin_version":"x","out_dir":"o","web":{"bind":"0.0.0.0","port":8100,"mode":"server"},
            "worlds":[],"paused":true}"#,
    )
    .unwrap();
    match msg {
        PluginMsg::Hello { paused, .. } => assert!(paused),
        other => panic!("expected hello, got {other:?}"),
    }
}
