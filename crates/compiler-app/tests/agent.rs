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
    let trend = client.call(
        "benchmark_history",
        json!({"run_id":baseline["run_id"],"limit":1}),
    );
    assert_eq!(trend["project_benchmarks"], 2);
    assert_eq!(trend["next_offset"], 1);
    assert!(trend["runs"][0]["cases"][0]["median_seconds"].is_number());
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
    let ranking = client.call(
        "optimization_opportunities",
        json!({"run_id":run["run_id"]}),
    );
    assert_eq!(ranking["opportunities"][0]["primary"]["file"], "buffers.py");
    assert_eq!(ranking["opportunities"][0]["primary"]["hot_line"], 1);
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

#[test]
fn performance_check_enforces_all_inputs_and_distinguishes_uncertainty() {
    let dir = tempfile::tempdir().unwrap();
    let save = |name: &str, time: f64, runs: usize, limit: f64| {
        let path = dir.path().join(name);
        let case = |n, seconds| json!({"size":n,"samples":vec![json!({"elapsed_seconds":seconds,"stdout_hash":"ok","counters":{"IPC":1.0/seconds,"max RSS (bytes)":1048576}});runs]});
        let report = json!({"version":1,"created":0,"machine":"test","build_seconds":0,
            "recipe":{"sizes":[10,20],"runs":runs,"performance":{"size_is_operations":true,"max_median_ms":limit}},
            "cases":[case(10,0.01),case(20,time)]});
        std::fs::write(&path, report.to_string()).unwrap();
        path
    };
    let run = |paths: &[&Path], code| {
        let output = Command::new(EXECUTABLE)
            .arg("check")
            .args(paths)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let base = save("baseline", 0.02, 10, 100.);
    let slow = save("slow", 0.04, 10, 100.);
    let fast = save("fast", 0.01, 10, 100.);
    let fail = save("fail", 0.02, 10, 15.);
    let short = save("short", 0.02, 3, 100.);
    let passing = run(&[&base], 0);
    assert_eq!(passing["cases"][1]["insights"]["ops_per_second"], 1000.);
    assert_eq!(passing["cases"][1]["insights"]["ns_per_op"], 1000000.);
    assert_eq!(run(&[&fail], 2)["status"], "failed");
    let changed = run(&[&slow, &base], 2);
    let rows = changed["changes"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r["metric"] == "IPC" && r["verdict"] == "diagnostic")
    );
    assert_eq!(rows.iter().filter(|r| r["regression"] == true).count(), 1);
    assert_eq!(run(&[&fast, &base], 0)["status"], "passed");
    assert_eq!(run(&[&short, &short], 3)["status"], "inconclusive");
}

#[test]
fn embedded_counter_dashboard_handles_missing_events() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("stat"),
        "100;;branches\n3;;branch-misses\n<not supported>;;cache-misses\n",
    )
    .unwrap();
    let status = Command::new(EXECUTABLE)
        .current_dir(dir.path())
        .args(["advanced", "--out", "report", "counters", "--input", "stat"])
        .status()
        .unwrap();
    assert!(status.success());
    let report: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("report/report.json")).unwrap())
            .unwrap();
    assert_eq!(report["Rates"][0]["Branch miss %"], 3.0);
    assert!(report["Rates"][0]["Cache miss %"].is_null());
    assert!(dir.path().join("report/index.html").is_file());
}

#[test]
fn advanced_tools_share_schemas_results_and_guards() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::start(root.path());
    client.request("initialize",json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
    client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let schemas = client.request("tools/list", json!({}));
    let cli = Command::new(EXECUTABLE)
        .args(["agent", "tools"])
        .output()
        .unwrap();
    let tools: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(tools, schemas["result"]["tools"]);
    assert_eq!(tools.as_array().unwrap().len(), 25);
    assert_eq!(
        client.call("system_capabilities", json!({}))["platform"],
        std::env::consts::OS
    );
    let file = root.path().join("input.rs");
    std::fs::write(&file,"fn pass(x:Vec<u8>){read(x)}\nfn read(y:Vec<u8>){y.len();}\nfn escape(x:Vec<u8>)->Vec<u8>{x}").unwrap();
    let rows = client.call("ownership_analysis", json!({"file":file}));
    assert_eq!(
        rows["parameters"][0]["classification"],
        "likely_non_escaping"
    );
    assert_eq!(rows["parameters"][2]["classification"], "unknown");
    let probes = root.path().join("events.jsonl");
    std::fs::write(&probes,r#"{"name":"task","kind":"task","polls":1,"poll_ns":40,"max_poll_ns":40,"outside_poll_ns":200,"completed":true}
{"name":"queue","kind":"lock","contended":true,"acquire_ns":100,"held_ns":10}
{"name":"Demo","kind":"layout","bytes":8,"align":8,"fields":[{"field":"a","bytes":4,"offset":0}]}"#).unwrap();
    for (name, section) in [
        ("lock_contention", "Mutex contention"),
        ("tokio_profile", "Async tasks"),
        ("struct_layout", "Struct layout"),
    ] {
        let response = client.call(name, json!({"input":probes}));
        assert_eq!(response["counts"][section], 1);
        assert!(Path::new(response["report"].as_str().unwrap()).exists());
    }
    let stat = root.path().join("stat.csv");
    std::fs::write(&stat, "20;;cycles\n40;;instructions\n").unwrap();
    let counters = client.call("hardware_counters", json!({"input":stat}));
    assert_eq!(counters["sections"]["Rates"][0]["IPC"], 2.0);
    let recipe = json!({"directory":root.path(),"command":["/usr/bin/true"],"warmups":0,"runs":2,"performance":{"max_median_ms":10000}});
    let result = client.call(
        "run_optimization_workflow",
        json!({"recipe":recipe,"tests":true,"scan":true}),
    );
    assert_eq!(result["status"], "passed");
    assert_eq!(result["tests"]["passed"], true);
    assert_eq!(result["time"]["languages"][0]["functions"], 3);
    let budget = client.call(
        "check_performance_budget",
        json!({"current":result["benchmark"]["run_id"]}),
    );
    assert_eq!(budget, result["budget"]);
    for (name, args) in [
        ("microbenchmark", json!({"recipe":recipe})),
        ("start_profiling", json!({"pid":0})),
        ("stop_profiling", json!({"session_id":"../"})),
        (
            "hardware_counters",
            json!({"input":stat,"command":["false"]}),
        ),
        ("system_capabilities", json!({"extra":true})),
    ] {
        assert_eq!(
            client.request("tools/call", json!({"name":name,"arguments":args}))["result"]["isError"],
            true
        );
    }
}

#[test]
fn rust_analysis_explains_the_dominant_call_and_buffer_reuse() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("sim.rs"),
        "
fn avoid(peers: &[u8]) { for _ in -10..=10 { for _ in peers {} } }
fn step(buf: &mut Vec<u8>, xs: &[u8]) {
    buf.clear();
    buf.extend(xs.iter().copied());
    for _ in xs { avoid(buf); }
}
",
    )
    .unwrap();
    let out = Command::new(EXECUTABLE)
        .current_dir(dir.path())
        .args(["agent", "analyze", "--query", "step"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    let row = &result["candidates"][0];
    assert_eq!(row["loop_o"], "O(n²)");
    assert_eq!(row["time_confidence"], "heuristic");
    assert_eq!(row["time_line"], 6);
    assert_eq!(row["space"]["order"], "S(n)");
    assert_eq!(row["space"]["basis"], "possible_buffer_reuse");
    assert!(
        row["findings"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("call avoid")
    );
}

#[test]
fn phase_one_evidence_keeps_original_fields() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("work.rs"),
        "fn regions(n:usize){\nlet a=vec![0;n];\nlet b=a;\nb.len();\nwhile check(){}\n}",
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(EXECUTABLE)
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let json = run(&["agent", "analyze"]);
    let result: Value = serde_json::from_slice(&json.stdout).unwrap();
    let row = &result["candidates"][0];
    assert_eq!(row["loop_o"], "Unknown");
    assert_eq!(row["space"]["order"], "S(n)");
    assert_eq!(row["space"]["peak_items"], "S(n)");
    assert_eq!(row["space"]["retained_items"], "S(1)");
    assert_eq!(row["space"]["operation"], "vec!");
    assert_eq!(row["space"]["line"], 2);
    assert_eq!(row["space"]["cumulative_items"], "O(n)");
    assert_eq!(row["findings"][0]["line"], 5);
    let cli = run(&["analyze"]);
    let report = String::from_utf8_lossy(&cli.stdout);
    assert!(
        report.contains("L2") && report.contains("standard vec!") && report.contains("progress"),
        "{report}"
    );
}
