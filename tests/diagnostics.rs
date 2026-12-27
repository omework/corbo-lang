use serde_json::Value;
use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

fn report(cmd: &str, text: &str, code: &str) -> Value {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corbo-report-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.crb");
    if !text.is_empty() {
        fs::write(&path, text).unwrap();
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_corboc"));
    command.arg(cmd).arg(&path).args(["--error-format", "json"]);
    if cmd == "build" {
        command.arg("--cxx").arg(dir.join("missing-tool"));
    }
    let out = command.output().unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    let errors: Value = serde_json::from_str(&stderr).expect(&stderr);
    assert_eq!(out.status.success(), code.is_empty(), "{stderr}");
    if code.is_empty() {
        assert_eq!(errors, serde_json::json!([]));
        return errors;
    }
    let d = &errors[0];
    assert_eq!(d["code"], code, "{stderr}");
    assert_eq!(d["severity"], "error");
    for debug in ["TypeId(", "NodeId(", "SymbolId(", "BodyKey {", "LabelId("] {
        assert!(!stderr.contains(debug), "{stderr}")
    }
    assert!(
        Command::new(env!("CARGO_BIN_EXE_corboc"))
            .args(["explain", code])
            .output()
            .unwrap()
            .status
            .success()
    );
    d.clone()
}

#[test]
fn syntax_and_names_supply_precise_edits() {
    for (text, code, old, new) in [
        (
            "fn main() i64 {\n    let value = 42\n    return value;\n}",
            "E0101",
            "",
            ";",
        ),
        (
            "fn main() i64 {\n    let value = 42;\n    return vlaue;\n}",
            "E0201",
            "vlaue",
            "value",
        ),
    ] {
        let d = report("check", text, code);
        let edit = &d["suggestions"][0]["edits"][0];
        let loc = &edit["location"];
        assert_eq!(loc, &d["primary"]["location"]);
        let range = loc["start"].as_u64().unwrap() as usize..loc["end"].as_u64().unwrap() as usize;
        assert_eq!(&text[range.clone()], old);
        assert_eq!(edit["replacement"], new);
        let mut fixed = text.to_owned();
        fixed.replace_range(range, new);
        report("check", &fixed, "");
    }
}
#[test]
fn typed_labels_and_transfer_sites() {
    let d = report("check", "fn main(){let x:i64=true;}", "E0301");
    assert_eq!(d["message"], "expected i64, found bool");
    assert_eq!(d["secondary"][0]["message"], "declared type");
    let d = report(
        "check",
        "struct Item {new(){}}\nfn consume(item: retain Item) {}\nfn main(){\nlet item=Item::new();\nconsume(item);\nconsume(item);\n}",
        "E0401",
    );
    assert_eq!(d["primary"]["location"]["line"], 6);
    for line in [2, 4, 5] {
        assert!(
            d["secondary"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l["location"]["line"] == line),
            "{d}"
        );
    }
    report(
        "check",
        "struct Item {new(){}} fn use_it(item:Item){} fn main(){let item=Item::new();let h:=item;use_it(item);}",
        "E0402",
    );
    report("check", "fn change(x:read i64){x=1;}", "E0501");
}
#[test]
fn driver_reports_failures_at_their_responsible_stage() {
    report("check", "", "E0001");
    report(
        "check",
        "struct Leaf{n:u64;new(){self.n=1;}}struct Holder{leaf:Leaf;}fn leaf()Leaf{return Leaf::new();}fn repeat(holder:Holder,n:i64){while n>0{if n>1{holder.leaf=leaf();}n-=1;}}fn main(){}",
        "E0602",
    );
    report("check", "const N:i64=1/0;fn main(){}", "E0704");
    report("emit-cpp", "fn library(){}", "E0801");
    report("build", "fn main(){}", "E0901");
}

#[test]
fn call_and_member_explanations_name_the_source_contract() {
    let d = report("check", "fn f(a:i64){}\nfn main(){f(true);}", "E0301");
    assert_eq!(d["secondary"][0]["message"], "parameter declared here");
    let d = report("check", "fn f(a:i64){}fn main(){f();}", "E0305");
    assert_eq!(d["message"], "expected 1 argument, found 0");
    let d = report("check", "fn main(){let x=2; x.foo();}", "E0303");
    assert_eq!(d["message"], "`i64` has no member `foo`");
    assert_eq!(d["primary"]["location"]["column"], 22);
    let d = report("check", "fn main() bool {return 1;}", "E0301");
    assert_eq!(d["secondary"][0]["message"], "declared return type");
}
#[test]
fn terminal_reports_and_manifest_spans() {
    let root = std::env::temp_dir().join(format!("diag-package-{}", std::process::id()));
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("package.toml"),
        "[package]\nname=\"demo\"\n[unknown]\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_corboc"))
            .arg("check")
            .arg(&root)
            .args(args)
            .env("NO_COLOR", "1")
            .output()
            .unwrap()
    };
    let human = String::from_utf8(run(&[]).stderr).unwrap();
    assert!(
        human.contains("package.toml:3:1")
            && human.contains("3 | [unknown]")
            && !human.contains('\x1b'),
        "{human}"
    );
    fs::write(root.join("package.toml"), "[package]\nname=\"demo\"\n").unwrap();
    fs::write(root.join("src/main.crb"), "fn main() {let value = 2\n}").unwrap();
    let human = String::from_utf8(run(&[]).stderr).unwrap();
    assert!(
        human.contains("error[E0101]")
            && human.contains("help: Insert `;`")
            && human.contains("let value = 2;"),
        "{human}"
    );
    fs::remove_dir_all(root).unwrap();
}
