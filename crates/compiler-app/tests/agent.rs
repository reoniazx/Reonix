use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};

const EXECUTABLE: &str = env!("CARGO_BIN_EXE_reonix");

struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next_id: u64,
}

impl Client {
    fn start(root: &Path) -> Self {
        let mut child = Command::new(EXECUTABLE)
            .arg("--mcp")
            .env("REONIX_LAB_PATH", root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start MCP process");
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
            next_id: 1,
        }
    }

    fn send(&mut self, message: Value) {
        writeln!(self.input, "{message}").unwrap();
        self.input.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let message: Value = serde_json::from_str(&line).expect("valid MCP response on stdout");
        assert_eq!(message["id"], id);
        message
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let response = self.request("tools/call", json!({"name":tool,"arguments":arguments}));
        let result = &response["result"];
        assert_eq!(result["isError"], false, "{response}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn agent_mcp_workflow_shares_compact_lab_reports_with_cli() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    let lab = root.path().join("lab");
    std::fs::create_dir(&project).unwrap();
    let file = project.join("work.rs");
    std::fs::write(&file, "fn work(xs: &[String]) {\n    for x in xs {\n        for y in xs {\n            let copy = x.clone();\n            println!(\"{copy} {y}\");\n        }\n    }\n}\n").unwrap();
    let mut client = Client::start(&lab);
    let result = client.request("initialize", json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
    assert_eq!(result["result"]["protocolVersion"], "2025-11-25");
    client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let result = client.request("tools/list", json!({}));
    assert!(
        result["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "run_lab")
    );
    let scan = client.call("analyze_project", json!({"root":project,"limit":1}));
    assert_eq!(scan["files"], 1);
    assert_eq!(scan["candidates"][0]["file"], "work.rs");
    assert_eq!(scan["candidates"][0]["depth"], 2);
    let inspection = client.call(
        "inspect_code",
        json!({"file":file,"start_line":4,"end_line":4}),
    );
    assert_eq!(inspection["function"]["name"], "work");
    assert!(
        inspection["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["reason"].as_str().unwrap().contains("clone"))
    );
    let recipe = json!({"name":"Agent benchmark","directory":project,"command":["/usr/bin/true"],"runs":2,"warmups":0,"expected_stdout":""});
    let baseline = client.call("run_lab", json!({"action":"benchmark","recipe":recipe}));
    let candidate = client.call("run_lab", json!({"action":"benchmark","recipe":recipe}));
    assert_ne!(baseline["run_id"], candidate["run_id"]);
    assert_eq!(baseline["cases"][0]["samples"], 2);
    assert!(baseline["cases"][0]["elapsed_seconds"]["median"].is_number());
    let compare = client.call(
        "compare_lab_runs",
        json!({"baseline":baseline["run_id"],"current":candidate["run_id"],"limit":1}),
    );
    assert_eq!(compare["stdout_verified"], true);
    assert_eq!(compare["changes"][0]["metric"], "elapsed (s)");
    assert!(compare["changes"][0]["speedup"].is_number());
    let history = client.call("list_lab_runs", json!({"project":project,"limit":1}));
    assert_eq!(history["run_count"], 2);
    assert_eq!(history["next_offset"], 1);
    let saved = client.call("read_lab_run", json!({"run_id":baseline["run_id"]}));
    assert_eq!(saved, baseline);
    let artifact = client.call(
        "read_lab_artifact",
        json!({
            "run_id":baseline["run_id"],"file":"samples.csv","query":"elapsed (s)","limit":1
        }),
    );
    assert_eq!(artifact["match_count"], 2);
    assert_eq!(artifact["next_offset"], 1);
    let output = Command::new(EXECUTABLE)
        .env("REONIX_LAB_PATH", &lab)
        .args([
            "agent",
            "read_lab_run",
            &json!({"run_id":baseline["run_id"]}).to_string(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        baseline
    );
    let test = client.call(
        "run_lab",
        json!({"action":"test","recipe":{"directory":project,"command":["/usr/bin/false"]}}),
    );
    assert_eq!(test["passed"], false);
    assert_eq!(test["failed_count"], 1);
    let invalid = client.request(
        "tools/call",
        json!({"name":"read_lab_run","arguments":{"run_id":"../outside"}}),
    );
    assert_eq!(invalid["result"]["isError"], true);
    let unknown = client.request("tools/call", json!({"name":"unknown"}));
    assert_eq!(unknown["error"]["code"], -32602);
    assert_eq!(client.request("ping", json!({}))["result"], json!({}));
}

#[test]
fn mcp_cancellation_releases_the_worker_for_subsequent_calls() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::start(&root.path().join("lab"));
    client.request("initialize", json!({"protocolVersion":"2025-06-18"}));
    let marker = root.path().join("started");
    let id = client.next_id;
    client.next_id += 1;
    client.send(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{
        "name":"run_lab","arguments":{"action":"test","recipe":{
            "directory":root.path(),"command":["/bin/sh","-c","touch \"$1\"; sleep 30","sh",marker],"timeout_seconds":15
        }}
    }}));
    let start = Instant::now();
    while !marker.exists() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(marker.exists(), "workload started before cancellation");
    client.send(
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}}),
    );
    let start = Instant::now();
    let result = client.call("list_lab_runs", json!({}));
    assert_eq!(result["run_count"], 0);
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "cancelled job should release the worker"
    );
}

#[test]
fn terminal_help_and_ranked_analysis() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(EXECUTABLE)
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    for args in [
        vec!["help"],
        vec!["--help"],
        vec!["agent", "help"],
        vec!["analyze", "--help"],
    ] {
        let out = run(&args);
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("--sort"));
    }
    std::fs::write(
        dir.path().join("work.rs"),
        "fn fixed() { for i in 0..2 { for j in 0..3 { for k in 0..4 {} } } }
fn pairs(n: usize) {
    let mut out = Vec::new();
    for i in 0..n {
        for j in 0..n {
            out.push((i,j));
        }
    }
}",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("items.py"),
        "def items(xs):\n    return [x for x in xs]\n",
    )
    .unwrap();
    let out = run(&["agent", "analyze", "--limit", "1"]);
    assert!(out.status.success(), "{:?}", out.stderr);
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    let row = &value["candidates"][0];
    assert_eq!(row["name"], "pairs");
    assert_eq!(row["loop_o"], "O(n²)");
    assert_eq!(row["time_line"], 5);
    assert_eq!(row["space"]["order"], "S(n²)");
    assert_eq!(row["space"]["line"], 6);
    assert_eq!(value["next_offset"], 1);
    let out = run(&["analyze", ".", "--sort", "space", "--json", "--offset", "1"]);
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["candidates"][0]["space"]["order"], "S(n)");
    assert_eq!(value["candidate_count"], 2);
    let out = run(&["analyze", "--sort", "space", "--query", "pairs"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("work.rs:6"));
    for args in [
        vec!["agent", "analyze", "--sort", "oops"],
        vec!["analyze", "--limit", "0"],
        vec!["analyze", "--query"],
        vec!["bad-command"],
    ] {
        let out = run(&args);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
}

#[test]
fn heap_sites_pages_saved_python_paths_over_mcp() {
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("buffers.py");
    std::fs::write(&script, "big=bytearray(200000)\nsmall=bytearray(50000)\n").unwrap();
    let mut client = Client::start(&root.path().join("lab"));
    client.request("initialize",json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
    client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let run = client.call(
        "run_lab",
        json!({"action":"heap","recipe":{"directory":root.path(),"command":["python3",script]}}),
    );
    let mut args = json!({"run_id":run["run_id"],"query":"BUFFERS.PY","limit":1});
    let page = client.call("heap_sites", args.clone());
    assert_eq!(page["basis"], "python_live");
    assert_eq!(page["next_offset"], 1);
    assert_eq!(page["sites"][0]["location"]["line"], 1);
    assert!(page["sites"][0]["live_bytes"].as_u64().unwrap() >= 200000);
    assert!(page["sites"][0]["peak_bytes"].is_null());
    args["offset"] = json!(1);
    let next = client.call("heap_sites", args.clone());
    assert_eq!(next["sites"][0]["location"]["line"], 2);
    args["sort"] = json!("peak");
    let err = client.request("tools/call", json!({"name":"heap_sites","arguments":args}));
    assert_eq!(err["result"]["isError"], true);
}
