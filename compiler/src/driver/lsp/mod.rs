//! Stdio is exclusively JSON-RPC. Input keeps draining while the single
//! compiler owner advances a document to its next stage boundary.
mod index;
mod position;
mod workspace;
use super::*;
use crate::ast::Span;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    sync::mpsc,
    time::{Duration, Instant},
};
use workspace::Workspace;

fn frame(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    let mut total = 0;
    loop {
        let mut line = String::new();
        let size = input.read_line(&mut line)?;
        if size == 0 {
            return Ok(None);
        }
        total += size;
        if total > 8192 {
            return Err(io::Error::other("oversized message header"));
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("Content-Length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let len = length
        .filter(|&n| n <= 32 * 1024 * 1024)
        .ok_or_else(|| io::Error::other("invalid Content-Length"))?;
    let mut body = vec![0; len];
    input.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body).unwrap_or(Value::Null)))
}

fn send(value: Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(&value)?;
    let mut out = io::stdout().lock();
    write!(out, "Content-Length: {}\r\n\r\n", bytes.len())?;
    out.write_all(&bytes)?;
    out.flush()
}
fn error(id: &Value, code: i32, message: &str) -> io::Result<()> {
    send(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
}
fn capabilities() -> Value {
    json!({"capabilities":{
        "positionEncoding":"utf-16",
        "textDocumentSync":{"openClose":true,"change":2,"save":{"includeText":true}},
        "definitionProvider":true,"referencesProvider":true,"hoverProvider":true,
        "renameProvider":{"prepareProvider":true},
        "completionProvider":{"triggerCharacters":[".",":"]},
        "semanticTokensProvider":{"legend":{"tokenTypes":index::TOKENS,"tokenModifiers":["declaration"]},"full":true},
        "codeActionProvider":{"codeActionKinds":["quickfix"]}
    },"serverInfo":{"name":"corboc","version":env!("CARGO_PKG_VERSION")}})
}

pub(super) fn run(load: LoadOptions, target: Option<Target>) -> i32 {
    match serve(Workspace::new(load, target)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("corboc lsp: {e}");
            1
        }
    }
}
fn serve(mut ws: Workspace) -> io::Result<i32> {
    let (tx, rx) = mpsc::sync_channel(128);
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(Some(message)) = frame(&mut input) {
            if tx.send(message).is_err() {
                break;
            }
        }
    });
    let mut ready = false;
    let mut shutdown = false;
    loop {
        let msg = if let Some(due) = ws.deadline().filter(|_| !shutdown) {
            match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    ws.advance()?;
                    continue;
                }
                Err(_) => break,
                Ok(m) => m,
            }
        } else {
            match rx.recv() {
                Ok(m) => m,
                Err(_) => break,
            }
        };
        if msg.is_null() {
            error(&Value::Null, -32700, "Invalid JSON")?;
            continue;
        }
        let Some(method) = msg["method"].as_str() else {
            continue;
        };
        if method == "exit" {
            return Ok(i32::from(!shutdown));
        }
        let params = &msg["params"];
        let Some(id) = msg.get("id") else {
            if ready && !shutdown {
                ws.notify(method, params)?
            }
            continue;
        };
        if shutdown || (ready && method == "initialize") {
            error(id, -32600, "Invalid server state")?;
            continue;
        }
        if !ready && method != "initialize" {
            error(id, -32002, "Initialize the server first")?;
            continue;
        }
        let result = match method {
            "initialize" => {
                ready = true;
                ws.document_changes(
                    params["capabilities"]["workspace"]["workspaceEdit"]["documentChanges"] == true,
                );
                capabilities()
            }
            "shutdown" => {
                shutdown = true;
                Value::Null
            }
            "textDocument/hover"
            | "textDocument/definition"
            | "textDocument/references"
            | "textDocument/completion"
            | "textDocument/semanticTokens/full"
            | "textDocument/prepareRename"
            | "textDocument/rename"
            | "textDocument/codeAction" => match ws.request(method, params) {
                Ok(result) => result,
                Err(reason) => {
                    error(id, -32602, reason)?;
                    continue;
                }
            },
            _ => {
                error(id, -32601, "Unsupported method")?;
                continue;
            }
        };
        send(json!({"jsonrpc":"2.0","id":id,"result":result}))?;
    }
    Ok(i32::from(!shutdown))
}
