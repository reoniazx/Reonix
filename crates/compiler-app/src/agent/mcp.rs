//! MCP stdio transport. One worker serializes measurements; the reader handles
//! cancellation and discovery while a tool is running.
use super::{INSTRUCTIONS, STACK_SIZE, call, clip, tools};
use anyhow::{Context, Result};
use compiler_core::trace::Cancellation;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, Write},
    sync::{Arc, Mutex, mpsc},
};

const PROTOCOL: &str = "2025-11-25";
const SUPPORTED_PROTOCOLS: &[&str] = &[PROTOCOL, "2025-06-18", "2024-11-05"];

type Pending = Arc<Mutex<HashMap<String, Cancellation>>>;

struct Job {
    id: Value,
    name: String,
    arguments: Value,
    cancel: Cancellation,
}

fn response(id: Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn send(message: &Value) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, message)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

fn tool_result(result: Result<Value>) -> Value {
    let (text, failed) = match result {
        Ok(value) => (value.to_string(), false),
        Err(error) => (clip(&format!("{error:#}"), 1800), true),
    };
    json!({"content":[{"type":"text","text":text}],"isError":failed})
}

fn worker(jobs: mpsc::Receiver<Job>, pending: Pending) -> Result<()> {
    let mut cache = crate::analysis::ScanCache::default();
    for job in jobs {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            call(&job.name, job.arguments, &job.cancel, Some(&mut cache))
        }))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("Tool panicked")));
        // Removal and the cancellation check share the lock, so late cancellation
        // cannot accidentally cancel a subsequent request with the same ID.
        let cancelled = {
            let mut active = pending.lock().expect("pending MCP requests");
            active.remove(&job.id.to_string());
            job.cancel.is_cancelled()
        };
        if !cancelled {
            send(&response(job.id, tool_result(result)))?;
        }
    }
    Ok(())
}

/// Expose workbench tools through newline-delimited JSON-RPC over stdin/stdout.
pub(crate) fn serve() -> Result<()> {
    let (sender, receiver) = mpsc::channel();
    let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
    let worker_pending = Arc::clone(&pending);
    let worker = std::thread::Builder::new()
        .name("mcp-tools".into())
        .stack_size(STACK_SIZE)
        .spawn(move || worker(receiver, worker_pending))?;
    let result = read_requests(&sender, &pending);
    // A disconnected client must not leave its workload running in the background.
    for token in pending.lock().expect("pending MCP requests").values() {
        token.cancel();
    }
    drop(sender);
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("MCP tool worker panicked"))??;
    result
}

fn read_requests(sender: &mpsc::Sender<Job>, pending: &Pending) -> Result<()> {
    let mut initialized = false;
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(message) => message,
            Err(_) => {
                send(&error(Value::Null, -32700, "Parse error"))?;
                continue;
            }
        };
        let id = message.get("id");
        let Some(method) = message
            .get("method")
            .and_then(Value::as_str)
            .filter(|_| message["jsonrpc"] == "2.0")
        else {
            send(&error(
                id.filter(|id| valid_id(id)).cloned().unwrap_or(Value::Null),
                -32600,
                "Invalid request",
            ))?;
            continue;
        };
        let params = &message["params"];
        let Some(id) = id else {
            if method == "notifications/cancelled"
                && let Some(request_id) = params.get("requestId")
                && let Some(cancel) = pending
                    .lock()
                    .expect("pending MCP requests")
                    .get(&request_id.to_string())
            {
                cancel.cancel();
            }
            continue;
        };
        if !valid_id(id) {
            send(&error(Value::Null, -32600, "Invalid request ID"))?;
            continue;
        }
        let id = id.clone();
        if method == "tools/call" && initialized {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                send(&error(id, -32602, "Tool name required"))?;
                continue;
            };
            if !tools().iter().any(|tool| tool["name"] == name) {
                send(&error(
                    id,
                    -32602,
                    &format!("Unknown tool: {}", clip(name, 100)),
                ))?;
                continue;
            }
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !arguments.is_object() {
                send(&error(id, -32602, "Tool arguments must be an object"))?;
                continue;
            }
            let cancel = Cancellation::default();
            {
                let mut active = pending.lock().expect("pending MCP requests");
                if active.contains_key(&id.to_string()) {
                    send(&error(id, -32600, "Request ID already in use"))?;
                    continue;
                }
                active.insert(id.to_string(), cancel.clone());
            }
            sender
                .send(Job {
                    id,
                    name: name.into(),
                    arguments,
                    cancel,
                })
                .context("MCP tool worker stopped")?;
            continue;
        }
        let reply = match method {
            "initialize" if !initialized => {
                if let Some(requested) = params["protocolVersion"].as_str() {
                    initialized = true;
                    let version = if SUPPORTED_PROTOCOLS.contains(&requested) {
                        requested
                    } else {
                        PROTOCOL
                    };
                    response(
                        id,
                        json!({
                            "protocolVersion":version,"serverInfo":{"name":"reonix","version":env!("CARGO_PKG_VERSION")},
                            "capabilities":{"tools":{"listChanged":false}},"instructions":INSTRUCTIONS
                        }),
                    )
                } else {
                    error(id, -32602, "protocolVersion required")
                }
            }
            "initialize" => error(id, -32600, "Session already initialized"),
            "ping" => response(id, json!({})),
            "tools/list" if initialized => response(id, json!({"tools":tools()})),
            _ if !initialized => error(id, -32002, "Initialize the MCP session first"),
            _ => error(id, -32601, "Method not found"),
        };
        send(&reply)?;
    }
    Ok(())
}
