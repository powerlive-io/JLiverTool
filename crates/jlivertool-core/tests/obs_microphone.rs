use futures::{SinkExt, StreamExt};
use jlivertool_core::{
    obs::{self, Mixer, ObsCommand, ObsConfig, ObsConnection, ObsState},
    ConfigStore,
};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::timeout,
};
use tokio_tungstenite::{accept_async, tungstenite::Message, WebSocketStream};

type Socket = WebSocketStream<TcpStream>;
const WAIT: Duration = Duration::from_secs(3);

#[test]
fn connection_fields_require_a_host_and_port_and_preserve_password_whitespace() {
    for host in [
        "",
        "ws://localhost",
        "me@localhost",
        "localhost:4455",
        "host/path",
    ] {
        assert!(ObsConnection::from_fields(host, "4455", String::new()).is_err());
    }
    for port in ["", "0", "65536", "abc"] {
        assert!(ObsConnection::from_fields("localhost", port, String::new()).is_err());
    }
    let addr = ObsConnection::from_fields(" ::1 ", " 4455 ", " fixture ".into()).unwrap();
    assert_eq!(
        (&*addr.host, addr.port, &*addr.password),
        ("[::1]", 4455, " fixture ")
    );
}

async fn recv(ws: &mut Socket) -> Value {
    let frame = timeout(WAIT, ws.next()).await.unwrap().unwrap().unwrap();
    serde_json::from_str(frame.to_text().unwrap()).unwrap()
}

async fn send(ws: &mut Socket, value: Value) {
    ws.send(Message::Text(value.to_string())).await.unwrap();
}

async fn reply(ws: &mut Socket, request: &Value, code: u16, data: Value) {
    send(
        ws,
        json!({"op":7,"d":{
            "requestType":request["d"]["requestType"], "requestId":request["d"]["requestId"],
            "requestStatus":{"result":code == 100,"code":code}, "responseData":data
        }}),
    )
    .await;
}

async fn event(ws: &mut Socket, name: &str, data: Value) {
    let intent = if name.starts_with("CurrentSceneCollection") {
        2
    } else {
        8
    };
    send(
        ws,
        json!({"op":5,"d":{"eventType":name,"eventIntent":intent,"eventData":data}}),
    )
    .await;
}

async fn state(rx: &mut mpsc::UnboundedReceiver<ObsState>) -> ObsState {
    timeout(WAIT, rx.recv()).await.unwrap().unwrap()
}

async fn mixer(rx: &mut mpsc::UnboundedReceiver<ObsState>) -> Mixer {
    match state(rx).await {
        ObsState::Connected(mixer) => mixer,
        other => panic!("expected an online mixer, got {other:?}"),
    }
}

async fn handshake(listener: &TcpListener) -> Socket {
    let (stream, _) = timeout(WAIT, listener.accept()).await.unwrap().unwrap();
    let mut ws = accept_async(stream).await.unwrap();
    send(
        &mut ws,
        json!({"op":0,"d":{"obsWebSocketVersion":"5.0.1","rpcVersion":1,
        "authentication":{"challenge":"nonce","salt":"salt"}}}),
    )
    .await;
    let identify = recv(&mut ws).await;
    assert_eq!(identify["op"], 1);
    // v5 challenge response for the test password, salt and nonce above.
    assert_eq!(
        identify["d"]["authentication"],
        "BM6LmxfmQGhG5SAC+9YzbVhHEfPIt/05ljvXvtBh6OM="
    );
    assert_eq!(identify["d"]["eventSubscriptions"].as_u64().unwrap() & 8, 8);
    ws
}

async fn accept_client(listener: &TcpListener) -> Socket {
    let mut ws = handshake(listener).await;
    send(&mut ws, json!({"op":2,"d":{"negotiatedRpcVersion":1}})).await;
    let request = recv(&mut ws).await;
    assert_eq!(request["d"]["requestType"], "GetVersion");
    reply(&mut ws, &request, 100, json!({"obsVersion":"28.0.0","obsWebSocketVersion":"5.0.1",
        "rpcVersion":1,"availableRequests":[],"supportedImageFormats":[],"platform":"test","platformDescription":"test"})).await;
    ws
}

async fn list_inputs(ws: &mut Socket, names: &[&str]) {
    let request = recv(ws).await;
    assert_eq!(request["d"]["requestType"], "GetInputList");
    let inputs: Vec<_> = names
        .iter()
        .map(|s| {
            json!({
                "inputName":s,"inputKind":"plugin_input","unversionedInputKind":"plugin_input"
            })
        })
        .collect();
    reply(ws, &request, 100, json!({"inputs":inputs})).await;
}

async fn accept_mixer(listener: &TcpListener) -> Socket {
    let mut ws = accept_client(listener).await;
    list_inputs(&mut ws, &["USB Mic", "Desktop", "Logo"]).await;
    for _ in 0..3 {
        let request = recv(&mut ws).await;
        assert_eq!(request["d"]["requestType"], "GetInputMute");
        let data = &request["d"]["requestData"];
        if data["inputName"] == "Logo" {
            reply(&mut ws, &request, 604, Value::Null).await;
        } else {
            reply(
                &mut ws,
                &request,
                100,
                json!({"inputMuted": data["inputName"] == "USB Mic"}),
            )
            .await;
        }
    }
    ws
}

async fn mute_probe(ws: &mut Socket, name: &str) -> Value {
    let probe = recv(ws).await;
    assert_eq!(probe["d"]["requestType"], "GetInputMute");
    assert_eq!(probe["d"]["requestData"]["inputName"], name);
    probe
}

async fn rename_during_discovery(
    ws: &mut Socket,
    states: &mut mpsc::UnboundedReceiver<ObsState>,
    old: &str,
    new: &str,
    muted: bool,
) {
    list_inputs(ws, &[old]).await;
    let probe = mute_probe(ws, old).await;
    // Queue the rename before letting the snapshot finish with ResourceNotFound.
    event(
        ws,
        "InputNameChanged",
        json!({"oldInputName":old,"inputName":new}),
    )
    .await;
    reply(ws, &probe, 600, Value::Null).await;
    assert!(mixer(states).await.inputs.is_empty());

    let probe = mute_probe(ws, new).await;
    reply(ws, &probe, 100, json!({"inputMuted":muted})).await;
    let recovered = mixer(states).await;
    assert_eq!(recovered.inputs.len(), 1);
    assert_eq!(recovered.microphone(), Some((new, muted)));
}

#[tokio::test]
async fn queued_renames_recover_the_selected_microphone_on_startup_and_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::with_path(dir.path().join("config.json")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    store
        .set_obs(&ObsConfig {
            enabled: true,
            connection: ObsConnection {
                port: listener.local_addr().unwrap().port(),
                password: "fixture".into(),
                ..Default::default()
            },
            microphone: Some("USB Mic".into()),
        })
        .unwrap();
    let (commands, rx) = mpsc::unbounded_channel();
    let (tx, mut states) = mpsc::unbounded_channel();
    let worker = tokio::spawn(obs::run(store.clone(), rx, move |s| tx.send(s).unwrap()));
    assert!(matches!(state(&mut states).await, ObsState::Connecting));
    let mut ws = accept_client(&listener).await;
    rename_during_discovery(&mut ws, &mut states, "USB Mic", "Studio Mic", true).await;

    event(
        &mut ws,
        "CurrentSceneCollectionChanged",
        json!({"sceneCollectionName":"Live"}),
    )
    .await;
    rename_during_discovery(&mut ws, &mut states, "Studio Mic", "Live Mic", false).await;
    assert_eq!(
        store.get_config().obs.microphone.as_deref(),
        Some("Live Mic")
    );

    // Renamed video-only or already removed inputs must not enter the mixer.
    for (name, code) in [("Logo", 604), ("Gone", 600)] {
        event(
            &mut ws,
            "InputNameChanged",
            json!({"oldInputName":"Other","inputName":name}),
        )
        .await;
        let probe = mute_probe(&mut ws, name).await;
        reply(&mut ws, &probe, code, Value::Null).await;
        let unchanged = mixer(&mut states).await;
        assert_eq!(unchanged.inputs.len(), 1);
        assert_eq!(unchanged.microphone(), Some(("Live Mic", false)));
    }
    drop(commands);
    worker.await.unwrap();
}

#[tokio::test]
async fn selected_microphone_follows_obs_and_stale_clicks_do_not_cross_connections() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let store = ConfigStore::with_path(path.clone()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = ObsConnection {
        port: listener.local_addr().unwrap().port(),
        password: "fixture".into(),
        ..Default::default()
    };
    let (commands, rx) = mpsc::unbounded_channel();
    let (tx, mut states) = mpsc::unbounded_channel();
    let worker = tokio::spawn(obs::run(store, rx, move |s| tx.send(s).unwrap()));
    assert!(matches!(state(&mut states).await, ObsState::Disconnected));
    commands.send(ObsCommand::Connect(addr)).unwrap();
    assert!(matches!(state(&mut states).await, ObsState::Connecting));
    let mut ws = accept_mixer(&listener).await;
    let snapshot = mixer(&mut states).await;
    let session = snapshot.session;
    assert_eq!(
        snapshot.inputs.keys().cloned().collect::<Vec<_>>(),
        ["Desktop", "USB Mic"]
    );
    assert!(
        snapshot.microphone().is_none(),
        "never guess which input is the microphone"
    );
    commands
        .send(ObsCommand::Select {
            session,
            input: Some("USB Mic".into()),
        })
        .unwrap();
    assert_eq!(
        mixer(&mut states).await.microphone(),
        Some(("USB Mic", true))
    );
    assert_eq!(
        ConfigStore::with_path(path.clone())
            .unwrap()
            .get_config()
            .obs
            .microphone
            .as_deref(),
        Some("USB Mic")
    );

    event(
        &mut ws,
        "InputMuteStateChanged",
        json!({"inputName":"USB Mic","inputMuted":false}),
    )
    .await;
    assert_eq!(
        mixer(&mut states).await.microphone(),
        Some(("USB Mic", false))
    );
    // An old footer or a different input must not send a write.
    for (id, name) in [
        (session + 1, "USB Mic"),
        (session, "Desktop"),
        (session, "USB Mic"),
    ] {
        commands
            .send(ObsCommand::SetMuted {
                session: id,
                input: name.into(),
                muted: true,
            })
            .unwrap();
    }
    let request = recv(&mut ws).await;
    assert_eq!(request["d"]["requestType"], "SetInputMute");
    assert_eq!(
        request["d"]["requestData"],
        json!({"inputName":"USB Mic","inputMuted":true})
    );
    assert!(states.try_recv().is_err(), "no optimistic mute indication");
    reply(&mut ws, &request, 100, Value::Null).await;
    assert_eq!(
        mixer(&mut states).await.microphone(),
        Some(("USB Mic", true))
    );

    event(
        &mut ws,
        "InputNameChanged",
        json!({"oldInputName":"USB Mic","inputName":"Studio Mic"}),
    )
    .await;
    assert_eq!(
        mixer(&mut states).await.microphone(),
        Some(("Studio Mic", true))
    );
    event(&mut ws, "InputRemoved", json!({"inputName":"Studio Mic"})).await;
    assert!(mixer(&mut states).await.microphone().is_none());
    commands
        .send(ObsCommand::Select {
            session,
            input: Some("Desktop".into()),
        })
        .unwrap();
    assert_eq!(
        mixer(&mut states).await.microphone(),
        Some(("Desktop", false))
    );
    drop(ws);
    assert!(matches!(state(&mut states).await, ObsState::Unavailable(_)));
    commands
        .send(ObsCommand::SetMuted {
            session,
            input: "Desktop".into(),
            muted: true,
        })
        .unwrap();
    assert!(matches!(
        timeout(Duration::from_secs(10), states.recv())
            .await
            .unwrap(),
        Some(ObsState::Connecting)
    ));
    let _ws = accept_mixer(&listener).await;
    let restored = mixer(&mut states).await;
    assert_ne!(restored.session, session);
    assert_eq!(restored.microphone(), Some(("Desktop", false)));
    commands.send(ObsCommand::Disconnect).unwrap();
    assert!(matches!(state(&mut states).await, ObsState::Disconnected));
    assert!(
        !ConfigStore::with_path(path)
            .unwrap()
            .get_config()
            .obs
            .enabled
    );
    drop(commands);
    worker.await.unwrap();
}

#[tokio::test]
async fn handshake_rejections_report_the_obs_close_code_without_echoing_server_data() {
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::with_path(dir.path().join("config.json")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = ObsConnection {
        port: listener.local_addr().unwrap().port(),
        password: "fixture".into(),
        ..Default::default()
    };
    assert!(!format!("{addr:?}").contains(&addr.password));
    let (commands, rx) = mpsc::unbounded_channel();
    let (tx, mut states) = mpsc::unbounded_channel();
    let worker = tokio::spawn(obs::run(store, rx, move |s| tx.send(s).unwrap()));
    assert!(matches!(state(&mut states).await, ObsState::Disconnected));
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;
    for (code, expected) in [(4009, "服务器密码"), (4010, "版本"), (4005, "握手")] {
        commands.send(ObsCommand::Connect(addr.clone())).unwrap();
        assert!(matches!(state(&mut states).await, ObsState::Connecting));
        let mut ws = handshake(&listener).await;
        ws.close(Some(CloseFrame {
            code: code.into(),
            reason: "private server detail".into(),
        }))
        .await
        .unwrap();
        let ObsState::Unavailable(message) = state(&mut states).await else {
            panic!("a rejected handshake must never expose the mixer");
        };
        assert!(
            message.contains(&code.to_string()) && message.contains(expected),
            "{message}"
        );
        assert_eq!(message.contains("密码"), code == 4009);
        assert!(!message.contains("private server detail") && !message.contains(&addr.password));
    }
    commands.send(ObsCommand::Connect(addr)).unwrap();
    assert!(matches!(state(&mut states).await, ObsState::Connecting));
    let _ws = accept_mixer(&listener).await;
    assert!(
        !mixer(&mut states).await.inputs.is_empty(),
        "manual retry can recover"
    );
    drop(commands);
    worker.await.unwrap();
}

#[tokio::test]
async fn startup_revalidates_the_saved_source_and_rejected_writes_never_look_muted() {
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::with_path(dir.path().join("config.json")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    store
        .set_obs(&ObsConfig {
            enabled: true,
            connection: ObsConnection {
                port: listener.local_addr().unwrap().port(),
                password: "fixture".into(),
                ..Default::default()
            },
            microphone: Some("Missing Mic".into()),
        })
        .unwrap();
    let (commands, rx) = mpsc::unbounded_channel();
    let (tx, mut states) = mpsc::unbounded_channel();
    let worker = tokio::spawn(obs::run(store, rx, move |s| tx.send(s).unwrap()));
    assert!(matches!(state(&mut states).await, ObsState::Connecting));
    let mut ws = accept_mixer(&listener).await;
    let snapshot = mixer(&mut states).await;
    assert!(snapshot.microphone().is_none());
    let session = snapshot.session;
    commands
        .send(ObsCommand::Select {
            session,
            input: Some("Desktop".into()),
        })
        .unwrap();
    assert_eq!(
        mixer(&mut states).await.microphone(),
        Some(("Desktop", false))
    );
    commands
        .send(ObsCommand::SetMuted {
            session,
            input: "Desktop".into(),
            muted: true,
        })
        .unwrap();
    let request = recv(&mut ws).await;
    reply(&mut ws, &request, 600, Value::Null).await;
    assert!(matches!(state(&mut states).await, ObsState::Unavailable(_)));
    drop(commands);
    worker.await.unwrap();
}
