use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn tap_keeps_the_response_out_of_storage_and_malformed_input_does_not_change_it() {
    let dir = std::env::temp_dir().join(format!("tokenrail-cli-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let invoke = |action: &str, input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tokenrail"))
            .env("TOKENRAIL_HOME", &dir)
            .arg(action)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let payload = r#"{"model":"my-model","response":"private response","prompt_eval_count":100,"eval_count":7}"#;
    let result = invoke("tap", payload);
    assert!(result.status.success());
    assert_eq!(result.stdout, payload.as_bytes());
    let filename = dir.join("usage.json");
    let data = std::fs::read_to_string(&filename).unwrap();
    assert!(!data.contains("private response"));
    assert!(!invoke("record", "bad json").status.success());
    assert_eq!(data, std::fs::read_to_string(filename).unwrap());
    assert!(
        String::from_utf8(invoke("status", "").stdout)
            .unwrap()
            .contains("my-model\t107 tokens")
    );
    let report = invoke("insights", "");
    assert!(report.status.success());
    let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    let days = report["days"].as_array().unwrap();
    assert_eq!(days.len(), 30);
    assert_eq!(days.last().unwrap()["tokens"], 107);
    assert!(report["rows"]["my-model"].is_object());
    assert!(report.get("alerts").is_none());
    assert!(!dir.join("insights.json").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sync_discovers_local_weights_once_and_status_tracks_hidden_usage() {
    let home = std::env::temp_dir().join(format!("tokenrail-discovery-{}", std::process::id()));
    let models = home.join("ollama");
    let manifests = models.join("manifests/registry.ollama.ai");
    let store = home.join("data");
    let mut files = vec![
        manifests.join("library/alpha/latest"),
        manifests.join("someone/custom/8b"),
        home.join(".lmstudio/models/publisher/repo/part.gguf"),
        home.join(".lmstudio/models/other/partial/config.json"),
        home.join(".cache/lm-studio/models/another/repo/model.safetensors"),
        home.join(".cache/lm-studio/models/publisher/repo/model.gguf"),
    ];
    for n in 0..5 {
        files.push(manifests.join(format!("library/zelda{n}/latest")));
    }
    for file in files {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    }
    let rail = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokenrail"));
        cmd.env("HOME", &home)
            .env("OLLAMA_MODELS", &models)
            .env("TOKENRAIL_HOME", &store);
        cmd
    };
    let run = |args: &[&str]| {
        let result = rail().args(args).output().unwrap();
        assert!(result.status.success(), "{:?}", result.stderr);
        String::from_utf8(result.stdout).unwrap()
    };
    assert!(run(&["sync"]).contains("discovered 9 local models"));
    assert!(run(&["sync"]).contains("discovered 0 local models"));
    let mut record = rail().arg("record").stdin(Stdio::piped()).spawn().unwrap();
    record
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"model":"zelda4:latest","prompt_eval_count":10,"eval_count":2}"#)
        .unwrap();
    assert!(record.wait().unwrap().success());
    let status = run(&["status", "--verbose"]);
    assert_eq!(status.lines().count(), 9);
    assert!(status.contains("publisher/repo") && status.contains("another/repo"));
    assert!(status.contains("someone/custom:8b") && !status.contains("partial"));
    assert!(status.lines().any(|l| l.starts_with("zelda4\t12 tokens")
        && l.contains("in 10 / out 2")
        && l.contains("hidden")));
    assert_eq!(status.matches("hidden").count(), 1);
    assert!(!run(&["status"]).contains("hidden"));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn agents_command_reports_detected_local_agents_and_syncs_pi_and_cline() {
    let home = std::env::temp_dir().join(format!("tokenrail-agents-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let store = home.join("store");
    let claude = home.join(".claude/projects");
    let pi = home.join(".pi/agent/sessions/proj");
    let cline = home.join(".config/Code/User/globalStorage/saoudrizwan.claude-dev/tasks/t1");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::create_dir_all(&pi).unwrap();
    std::fs::create_dir_all(&cline).unwrap();

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    std::fs::write(
        pi.join("s.jsonl"),
        format!(
            "{{\"type\":\"message\",\"id\":\"p1\",\"message\":{{\"role\":\"assistant\",\"model\":\"deepseek-v3\",\"usage\":{{\"input\":1200,\"output\":300}},\"timestamp\":{now_ms}}}}}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        cline.join("ui_messages.json"),
        format!(
            r#"[{{"ts":{now_ms},"type":"say","say":"api_req_started","partial":false,"text":"{{\"tokensIn\":800,\"tokensOut\":200}}"}}]"#
        ),
    )
    .unwrap();

    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_tokenrail"))
            .env("HOME", &home)
            .env("TOKENRAIL_HOME", &store)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .env_remove("PI_CODING_AGENT_DIR")
            .env_remove("OPENCODE_DATA")
            .env_remove("XDG_DATA_HOME")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        String::from_utf8(out.stdout).unwrap()
    };

    let agents = run(&["agents"]);
    assert!(agents.contains("Auto-capture: enabled"));
    assert!(agents.contains("Claude Code  detected"));
    assert!(agents.contains("Pi           detected"));
    assert!(agents.contains("Cline        detected"));
    assert!(agents.contains("Codex CLI    not found"));

    let sync = run(&["sync"]);
    assert!(sync.contains("Synced 2 new calls (2500 tokens)"));
    let status = run(&["status"]);
    assert!(status.contains("deepseek-v3\t1500 tokens"));
    assert!(status.contains("Cline\t1000 tokens"));

    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn companion_claims_default_logs_and_reports_quota_without_counting_cache_twice() {
    use std::fs;
    let home = std::env::temp_dir().join(format!("tokenrail-companion-{}", std::process::id()));
    let store = home.join("store");
    let logs = home.join(".claude/projects/test");
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&store).unwrap();
    fs::write(
        logs.join("session.jsonl"),
        r#"{"type":"assistant","message":{"id":"copy","model":"demo","usage":{"input_tokens":10}}}
"#,
    )
    .unwrap();
    fs::write(store.join("usage.json"),r#"{"live":[{"name":"Claude Code · demo","hidden":true,"token_cap":0,"daily":0,"rates":[0,0,0,0],"days":{}}]}"#).unwrap();
    let sidecar = store.join("account-usage.json");
    fs::write(&sidecar,r#"{"Invalid":{"window":"Unknown"},"Claude Code · demo":{"used":0.25,"window":"Session","reset":4102444800,"valid_until":4102444800,"weekly":4.2}}"#).unwrap();
    let run = |action: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_tokenrail"))
            .env_clear()
            .env("HOME", &home)
            .env("TOKENRAIL_HOME", &store)
            .arg(action)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(run("sync").contains("0 log files"));
    let status = run("status");
    assert_eq!(status.lines().count(), 1);
    assert!(status.contains("Session 25% used"));
    assert!(!status.contains("Week "));
    assert!(!status.contains("hidden"));
    let verbose = Command::new(env!("CARGO_BIN_EXE_tokenrail"))
        .env("TOKENRAIL_HOME", &store)
        .args(["status", "--verbose"])
        .output()
        .unwrap();
    assert!(verbose.status.success());
    assert!(
        String::from_utf8(verbose.stdout)
            .unwrap()
            .contains("hidden")
    );
    fs::write(
        &sidecar,
        r#"{"Claude Code · demo":{"used":0.25,"window":"Session","reset":1,"valid_until":1}}"#,
    )
    .unwrap();
    assert!(run("status").contains("No quota data"));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let set_quota = |until: u64| {
        let view = serde_json::json!({"Claude Code · demo": {
            "used":0.25, "window":"Session", "reset":now+3600,
            "valid_until":until,"fetched_at":now-120}});
        fs::write(&sidecar, view.to_string()).unwrap();
    };
    set_quota(now - 10);
    let offline = run("status");
    assert!(offline.contains("Cached session 25%"));
    assert!(!offline.contains("25% used"));
    set_quota(now + 600);
    let restored = run("status");
    assert!(restored.contains("Session 25% used"));
    assert!(!restored.contains("Cached"));
    fs::write(&sidecar, "{").unwrap();
    assert!(run("status").contains("No quota data"));
    fs::remove_file(&sidecar).unwrap();
    assert!(run("status").contains("No quota data"));
    assert!(run("sync").contains("1 log files"));
    fs::remove_dir_all(home).unwrap();
}
