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
