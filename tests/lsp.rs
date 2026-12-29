//! Drive the installed protocol through the real compiler binary. Files on
//! disk deliberately disagree with the open buffers in these tests.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
fn session(messages: Vec<Value>) -> Vec<Value> {
    session_with_library(messages, None)
}

fn session_with_library(messages: Vec<Value>, library: Option<&Path>) -> Vec<Value> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_corboc"));
    if let Some(dir) = library {
        command.env("CORBO_STDLIB_DIR", dir);
    }
    let mut child = command
        .args(["lsp", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for mut msg in [json!({"id":0,"method":"initialize","params":{"capabilities":{"workspace":{"workspaceEdit":{"documentChanges":true}}}}}),json!({"method":"initialized"})]
        .into_iter().chain(messages).chain([json!({"id":99,"method":"shutdown"}),json!({"method":"exit"})]){
        msg["jsonrpc"]=json!("2.0");
        let body=msg.to_string();
        write!(input,"Content-Length: {}\r\n\r\n{}",body.len(),body).unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let raw = String::from_utf8(output.stdout).unwrap();
    let mut remaining = raw.as_str();
    let mut replies = vec![];
    while !remaining.is_empty() {
        let (header, body) = remaining.split_once("\r\n\r\n").unwrap();
        let size = header
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse::<usize>()
            .unwrap();
        replies.push(serde_json::from_str::<Value>(&body[..size]).unwrap());
        remaining = &body[size..];
    }
    assert_eq!(replies.last().unwrap()["id"], 99);
    replies
}
fn reply(messages: &[Value], id: usize) -> &Value {
    let response = messages.iter().find(|m| m["id"] == id).unwrap();
    assert!(response.get("result").is_some(), "{response}");
    &response["result"]
}
fn uri(file: &Path) -> String {
    url::Url::from_file_path(file).unwrap().to_string()
}
fn open(uri: &str, text: &str) -> Value {
    json!({"method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"text":text,"languageId":"corbo","version":1}}})
}
fn request(id: u32, method: &str, uri: &str, line: usize, col: usize) -> Value {
    json!({"method":format!("textDocument/{method}"),"id":id,"params":{"textDocument":{"uri":uri},"position":{"line":line,"character":col}}})
}
fn change(uri: &str, v: i64, text: &str) -> Value {
    json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":v},"contentChanges":[{"text":text}]}})
}
#[test]
fn edits_are_versioned_utf16_and_diagnostics_clear() {
    let file = std::env::temp_dir().join(format!("corbo 🚀-{}.crb", std::process::id()));
    let uri = uri(&file);
    let source = "fn main() i64 {let s=\"🚀\";let value=1;return vlaue;}";
    let col = source.split("vlaue").next().unwrap().encode_utf16().count();
    let fix = request(1, "codeAction", &uri, 0, col);
    let range = json!({"start":{"line":0,"character":col},"end":{"line":0,"character":col+5}});
    let mut edit = change(&uri, 2, "value");
    edit["params"]["contentChanges"][0]["range"] = range.clone();
    let result = session(vec![
        open(&uri, source),
        fix,
        edit,
        change(&uri, 1, "bad stale text"),
        request(2, "hover", &uri, 0, col + 1),
        json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}}),
    ]);
    let changes = &reply(&result, 1)[0]["edit"]["documentChanges"][0];
    assert_eq!(changes["textDocument"]["version"], 1, "{result:?}");
    assert_eq!(changes["edits"][0]["range"], range);
    assert_eq!(changes["edits"][0]["newText"], "value");
    assert!(
        reply(&result, 2)["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("i64"),
        "{result:?}"
    );
    assert!(
        result
            .iter()
            .any(|m| m["params"]["version"] == 2 && m["params"]["diagnostics"] == json!([]))
    );
    assert!(!file.exists());
}

#[test]
fn package_navigation_references_and_rename_use_the_overlay_and_symbol_id() {
    let dir = std::env::temp_dir().join(format!("corbo-lsp-{}", std::process::id()));
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("package.toml"), "[package]\nname=\"demo\"\n").unwrap();
    let a = dir.join("src/main.crb");
    let b = dir.join("src/other.crb");
    fs::write(&a, "disk is invalid").unwrap();
    fs::write(&b, "fn other(){}").unwrap();
    let u = uri(&a);
    let v = uri(&b);
    let mut refs = request(2, "references", &u, 0, 23);
    refs["params"]["context"] = json!({"includeDeclaration":true});
    let mut rename = request(3, "rename", &u, 0, 23);
    rename["params"]["newName"] = json!("compute");
    let mut bad = rename.clone();
    bad["id"] = json!(7);
    bad["params"]["newName"] = json!("return");
    let result = session(vec![
        open(&u, "fn main() i64 {return answer();}"),
        open(
            &v,
            "fn answer() i64 {return 42;}\nfn other(){let answer=2;}",
        ),
        request(1, "definition", &u, 0, 23),
        refs,
        rename,
        request(4, "hover", &u, 0, 23),
        request(5, "semanticTokens/full", &u, 0, 0),
        request(6, "prepareRename", &u, 0, 23),
        bad,
    ]);
    assert_eq!(fs::read_to_string(&a).unwrap(), "disk is invalid");
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(reply(&result, 1)["uri"], v, "{result:?}");
    assert_eq!(reply(&result, 2).as_array().unwrap().len(), 2);
    assert_eq!(
        reply(&result, 3)["documentChanges"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(
        reply(&result, 4)["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("answer")
    );
    assert!(reply(&result, 5)["data"].as_array().unwrap().len() >= 10);
    assert_eq!(reply(&result, 6)["placeholder"], "answer");
    assert!(
        result
            .iter()
            .any(|m| m["id"] == 7 && m["error"]["code"] == -32602)
    );
}
#[test]
fn member_completions_and_ownership_diagnostics_follow_changes() {
    let u = uri(&std::env::temp_dir().join("corbo-completion.crb"));
    let prefix = "struct Item{n:i64;new(){self.n=5;}}\nfn main(){let item=Item::new();item.";
    let result = session(vec![
        open(&u, &format!("{prefix}n=2;}}")),
        request(1, "definition", &u, 1, 36),
        change(&u, 2, prefix),
        request(2, "completion", &u, 1, prefix.lines().last().unwrap().len()),
        change(
            &u,
            3,
            "struct Item{new(){}}fn take(x:retain Item){}fn main(){let i=Item::new();take(i);take(i);}",
        ),
        request(3, "codeAction", &u, 0, 0),
    ]);
    assert_eq!(
        reply(&result, 1)["range"]["start"]["character"],
        12,
        "{result:?}"
    );
    assert!(
        reply(&result, 2)
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["label"] == "n"),
        "{result:?}"
    );
    let d = result
        .iter()
        .find(|m| m["params"]["diagnostics"][0]["code"] == "E0401")
        .expect("ownership diagnostic");
    assert!(
        d["params"]["diagnostics"][0]["relatedInformation"]
            .as_array()
            .unwrap()
            .len()
            >= 2
    );
}

#[test]
fn completion_after_typing_a_new_receiver_uses_its_lexical_binding() {
    let u = uri(&std::env::temp_dir().join("corbo-new-receiver.corbo"));
    let prefix = "struct Data{value:i64;new(){self.value=0;}}\nfn main(){let d=Data::new(); ";
    let results = session(vec![
        open(&u, &format!("{prefix}}}")),
        request(1, "semanticTokens/full", &u, 0, 0),
        change(&u, 2, &format!("{prefix}d.}}")),
        request(
            2,
            "completion",
            &u,
            1,
            prefix.lines().last().unwrap().len() + 2,
        ),
    ]);
    let items = reply(&results, 2).as_array().unwrap();
    assert!(
        items.iter().any(|entry| entry["label"] == "value"),
        "{items:?}"
    );
    assert!(items.iter().all(|entry| entry["label"] != "new"));
}

#[test]
fn overloaded_new_navigates_to_the_selected_definition() {
    let u = uri(&std::env::temp_dir().join("corbo-overloads.crb"));
    let source = "struct Item {\n new() {}\n new(n: i64) {}\n}\nfn main() { let a = Item::new(1); let b = Item::new(); }";
    let line = source.lines().last().unwrap();
    let result = session(vec![
        open(&u, source),
        request(1, "definition", &u, 4, line.find("new").unwrap()),
        request(2, "definition", &u, 4, line.rfind("new").unwrap()),
    ]);
    assert_eq!(reply(&result, 1)["range"]["start"]["line"], 2, "{result:?}");
    assert_eq!(reply(&result, 2)["range"]["start"]["line"], 1, "{result:?}");
}

#[test]
fn incomplete_constructor_publishes_field_locations_and_clears_after_repair() {
    let u = uri(&std::env::temp_dir().join("corbo-incomplete-constructor.crb"));
    let result = session(vec![
        open(&u, "struct Data{\nleft:i64;\nright:i64;\nnew(){}\n}"),
        request(1, "codeAction", &u, 3, 0),
        change(
            &u,
            2,
            "struct Data{left:i64;right:i64;new(){self.left=1;self.right=2;}}",
        ),
        request(2, "codeAction", &u, 0, 0),
    ]);
    let d = result
        .iter()
        .map(|m| &m["params"]["diagnostics"][0])
        .find(|d| d["code"] == "E0414")
        .expect("constructor diagnostic");
    assert_eq!(d["range"]["start"]["line"], 3);
    let related = d["relatedInformation"].as_array().unwrap();
    assert_eq!(related.len(), 2);
    for (i, label) in related.iter().enumerate() {
        assert_eq!(label["location"]["range"]["start"]["line"], i + 1);
    }
    assert!(
        result
            .iter()
            .any(|m| m["params"]["version"] == 2 && m["params"]["diagnostics"] == json!([]))
    );
}

#[test]
fn missing_std_type_has_a_reviewable_import_and_variants_navigate_to_std() {
    let dir = std::env::temp_dir().join(format!("corbo-variant-lsp-{}", std::process::id()));
    fs::create_dir_all(dir.join("library")).unwrap();
    fs::write(
        dir.join("library/option.crb"),
        "#(type:T) pub enum Option{Some(T),None}",
    )
    .unwrap();
    let u = uri(&dir.join("caller.crb"));
    let source = "fn f()Option<i64>{return Some(1);}";
    let result = session_with_library(
        vec![
            open(&u, source),
            request(1, "codeAction", &u, 0, 6),
            change(&u, 2, &format!("use std::Option;\n{source}")),
            request(2, "definition", &u, 1, 26),
        ],
        Some(&dir.join("library")),
    );
    fs::remove_dir_all(dir).unwrap();
    let action = &reply(&result, 1)[0];
    assert_eq!(action["isPreferred"], false, "{result:?}");
    let edit = &action["edit"]["documentChanges"][0]["edits"][0];
    assert_eq!(edit["newText"], "use std::Option;\n");
    assert_eq!(edit["range"]["start"], json!({"line":0,"character":0}));
    assert!(
        reply(&result, 2)["uri"]
            .as_str()
            .unwrap()
            .ends_with("/option.crb"),
        "{result:?}"
    );
}

#[test]
fn wrong_std_import_has_a_reviewable_path_replacement() {
    let dir = std::env::temp_dir().join(format!("corbo-import-lsp-{}", std::process::id()));
    fs::create_dir_all(dir.join("library/sync")).unwrap();
    fs::write(dir.join("library/sync/mutex.crb"), "pub struct Mutex{}").unwrap();
    let u = uri(&dir.join("caller.crb"));
    let result = session_with_library(
        vec![
            open(&u, "use std::Mutex;\nfn f(m:Mutex){}"),
            request(1, "codeAction", &u, 0, 9),
        ],
        Some(&dir.join("library")),
    );
    fs::remove_dir_all(dir).unwrap();
    let action = &reply(&result, 1)[0];
    assert_eq!(action["isPreferred"], false, "{result:?}");
    let edit = &action["edit"]["documentChanges"][0]["edits"][0];
    assert_eq!(edit["newText"], "std::sync::Mutex");
    assert_eq!(edit["range"]["start"], json!({"line":0,"character":4}));
    assert_eq!(edit["range"]["end"], json!({"line":0,"character":14}));
}

#[test]
fn suspended_extraction_offers_the_split_at_the_later_use() {
    let u = uri(&std::env::temp_dir().join(format!("extract-{}.crb", std::process::id())));
    let source = "struct Item { n:i64; new() { self.n=42; } }
enum Outcome { Good(Item), #(?) Bad(i64) }
fn make() Outcome { return Outcome::Good(Item::new()); }
async fn wait() { yield; }
async fn application() i64 {
    let value = make()?.return(1);
    wait().await;
    let n = value.n;
    return n;
}
fn main() {}";
    let mut action = request(1, "codeAction", &u, 7, 12);
    action["params"]["range"] =
        json!({"start":{"line":7,"character":12},"end":{"line":7,"character":17}});
    let replies = session(vec![open(&u, source), action]);
    let fix = &reply(&replies, 1)[0];
    assert_eq!(fix["isPreferred"], false, "{replies:?}");
    let diagnostic = &fix["diagnostics"][0];
    assert_eq!(diagnostic["code"], "E0604");
    assert_eq!(
        diagnostic["range"]["start"],
        json!({"line":7,"character":12})
    );
    let edits = &fix["edit"]["documentChanges"][0]["edits"];
    assert_eq!(edits[0]["newText"], "    let result = make();\n");
    assert_eq!(edits[1]["newText"], "result");
    assert_eq!(edits[1]["range"]["start"], json!({"line":5,"character":16}));
}

#[test]
fn future_join_diagnostic_clears_after_propagating_await() {
    let file = std::env::temp_dir().join(format!("corbo-await-{}.crb", std::process::id()));
    let uri = uri(&file);
    let source = "async fn answer()i64{return 42;}async fn work()i64{return answer().join();}fn main(){let pending=work();}";
    let replies = session(vec![
        open(&uri, source),
        request(1, "codeAction", &uri, 0, 0),
        change(&uri, 2, &source.replace(".join()", ".await")),
        request(2, "codeAction", &uri, 0, 0),
    ]);
    let error = replies
        .iter()
        .map(|m| &m["params"]["diagnostics"][0])
        .find(|d| d["code"] == "E0303")
        .expect("reject join on an ordinary Future");
    let message = error["message"].as_str().unwrap();
    for detail in ["join()", ".await", "babi::spawn"] {
        assert!(message.contains(detail), "{error}");
    }
    assert!(replies.iter().any(|m| {
        m["params"]["version"] == 2 && m["params"]["diagnostics"] == json!([])
    }));
}
