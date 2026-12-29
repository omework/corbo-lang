use serde_json::Value;
use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

fn report(cmd: &str, text: &str, code: &str) -> Value {
    reported(cmd, text, code, None)
}

fn reported(cmd: &str, text: &str, code: &str, count: Option<usize>) -> Value {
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
    if let Some(count) = count {
        assert_eq!(errors.as_array().unwrap().len(), count, "{stderr}");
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
fn inherits_diagnostics_distinguish_the_source_and_the_result() {
    let d = report(
        "check",
        "struct T { new(x: retain i64) inherits x {} } fn main() {}",
        "E0407",
    );
    assert!(d["message"].as_str().unwrap().contains("`retain`"), "{d}");
    let d = report(
        "check",
        "fn empty(x: i64) inherits x {} fn main() {}",
        "E0407",
    );
    assert!(
        d["message"].as_str().unwrap().contains("unit result"),
        "{d}"
    );
    let d = report(
        "check",
        "struct T { new() {} } fn bad(source: read T) T inherits source {return T::new();} fn main() {}",
        "E0407",
    );
    assert!(d["message"].as_str().unwrap().contains("`source`"), "{d}");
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
const EXTRACT: &str = "enum Outcome { Good(Item), #(?) Bad(i64) }
struct Item { n: i64; new() { self.n = 42; } }
fn make() Outcome { return Outcome::Good(Item::new()); }
async fn application() i64 {
    let item = make()?.return(1);
    yield;
    let n = item.n;
    return n;
}
fn main() {}";

#[test]
fn suspended_extraction_points_to_the_use_and_offers_a_compiling_split() {
    let diagnostic = report("check", EXTRACT, "E0604");
    let primary = &diagnostic["primary"]["location"];
    assert_eq!(primary["line"], 7, "{diagnostic}");
    assert_eq!(primary["column"], 13);
    assert_eq!(
        primary["end"].as_u64().unwrap() - primary["start"].as_u64().unwrap(),
        4
    );
    assert!(
        diagnostic["primary"]["message"]
            .as_str()
            .unwrap()
            .contains("temporary result")
    );
    assert_eq!(diagnostic["secondary"][0]["location"]["line"], 5);
    assert_eq!(diagnostic["secondary"][1]["location"]["line"], 6);
    let suggestion = &diagnostic["suggestions"][0];
    assert_eq!(suggestion["applicability"], "review");
    assert!(
        suggestion["message"]
            .as_str()
            .unwrap()
            .contains("apply `?`")
    );
    let mut fixed = EXTRACT.to_owned();
    for edit in suggestion["edits"].as_array().unwrap().iter().rev() {
        let span = &edit["location"];
        fixed.replace_range(
            span["start"].as_u64().unwrap() as usize..span["end"].as_u64().unwrap() as usize,
            edit["replacement"].as_str().unwrap(),
        );
    }
    assert_eq!(
        fixed,
        EXTRACT.replace(
            "let item = make()",
            "let result = make();\n    let item = result"
        )
    );
    report("check", &fixed, "");
}

#[test]
fn extraction_suggestion_preserves_binding_type_and_avoids_name_collisions() {
    let source = EXTRACT.replace("let item =", "let result = 5;\n    let item: Item =");
    let d = report("check", &source, "E0604");
    let edits = &d["suggestions"][0]["edits"];
    assert_eq!(edits[0]["replacement"], "    let result2 = make();\n");
    assert_eq!(edits[1]["replacement"], "result2");
    let call = &edits[1]["location"];
    assert_eq!(
        &source[call["start"].as_u64().unwrap() as usize..call["end"].as_u64().unwrap() as usize],
        "make()"
    );
}

#[test]
fn extraction_does_not_blame_an_earlier_read_or_a_shadowing_binding() {
    let source = EXTRACT.replace(
        "yield;\n    let n = item.n;",
        "let n = item.n;\n    yield;\n    if n > 0 { let item = 9; return item; }",
    );
    let d = report("check", &source, "E0604");
    assert_eq!(d["primary"]["location"]["line"], 5, "{d}");
    assert_eq!(d["primary"]["location"]["column"], 16);
    assert!(
        !d["primary"]["message"]
            .as_str()
            .unwrap()
            .contains("used here")
    );
    report("check", &EXTRACT.replace("yield;", ""), "");
}

#[test]
fn one_generic_failure_per_written_application() {
    let source = "#(type:T is i64 | u64) struct Number {
        new(value:read T) {}
        fn first(self) {}
        fn second(self) {}
    }
    struct Data {}
    struct Uses { value: Number<Data>; }
    fn main() {}";
    let d = reported("check", source, "E0302", Some(1));
    let twice = source.replace("value: Number<Data>;", "x: Number<Data>; y: Number<Data>;");
    reported("check", &twice, "E0302", Some(2));
    assert_eq!(d["primary"]["location"]["line"], 7, "{d}");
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

#[test]
fn fixed_arrays_reject_invalid_extents_items_and_growth() {
    for (source, code, why) in [
        ("fn main(){let a:[u8;2]=[0;3];}", "E0301", "length 2"),
        (
            "fn main(){let a:[u8;2]=[1,2];let b:[u8]=a;}",
            "E0301",
            "[u8; 2]",
        ),
        ("fn main(){let a=[1,true];}", "E0301", "bool"),
        ("fn main(){let a:[u8;2]=[256;2];}", "E0307", "u8"),
        ("fn main(){let a=[0;0-1];}", "E0302", "usize"),
        ("fn main(){let a=[0;1/0];}", "E0302", "division by zero"),
        (
            "fn main(){let a=[0;18446744073709551615+1];}",
            "E0302",
            "usize",
        ),
        (
            "const N:usize=M;const M:usize=N;fn main(){let a=[0;N];}",
            "E0302",
            "cyclic",
        ),
        ("fn main(){let a=[0;3];a.push(3);}", "E0303", "push"),
        (
            "fn main(){let a=[0;3];a.drop_last();}",
            "E0303",
            "drop_last",
        ),
        ("fn main(){let a=[1;2];let x=a[2];}", "E0410", "bounds"),
    ] {
        let d = report("check", source, code);
        assert!(d["message"].as_str().unwrap().contains(why), "{d}");
    }
}

#[test]
fn fixed_arrays_cannot_duplicate_owners_or_overlap_live_elements() {
    let item = "struct Item{n:i64;new(){self.n=1;}}";
    report(
        "check",
        &format!("{item}fn main(){{let x=Item::new();let a=[x;3];}}"),
        "E0401",
    );
    report(
        "check",
        &format!("{item}fn main(){{let a=[Item::new();2];let x=a[0];}}"),
        "E0404",
    );
    for i in ["0", "i"] {
        report(
            "check",
            &format!("fn main(){{let a=[1,2];let i:usize=0;let x:=a[0];let y:=a[{i}];}}"),
            "E0406",
        );
    }
    let get = "fn get(a:[i64;2],i:usize)i64 leaves a - [i]{return a[i];}";
    report(
        "check",
        &format!("{get}fn main(){{let a=[1,2];let x:=get(a,0);let y:=get(a,0);}}"),
        "E0406",
    );
}

#[test]
fn constructor_overload_diagnostics() {
    for (source, code, message) in [
        (
            "struct Item{new(x:read i64){}pub new(y:retain i64){}}fn main(){}",
            "E0302",
            "duplicate constructor",
        ),
        (
            "struct Item{new(x:i64){}new(y:u8){}}fn main(){let a=Item::new(1);}",
            "E0305",
            "ambiguous constructor",
        ),
        (
            "struct Item{new(x:i64){}new(y:bool){}}fn main(){let a=Item::new();}",
            "E0305",
            "no matching constructor",
        ),
        (
            "struct Item{new(x:i64){}new(y:bool){}}fn main(){let a=Item::new(1.0);}",
            "E0305",
            "no matching constructor",
        ),
        (
            "struct Item{x:i64;new(){self.x=0;}new(b:bool){}}fn main(){let a=Item::new();}",
            "E0414",
            "initialize field `x`",
        ),
        (
            "struct Item{new(x:i64){}new(y:u8){}}struct Items:storage<Item>(items){items:[Item];new(){}alias push=new;system fn offset(self)usize{return 0;}}fn main(){let v=Items::new();v.push(1);}",
            "E0305",
            "ambiguous constructor",
        ),
    ] {
        let d = report("check", source, code);
        assert!(d["message"].as_str().unwrap().contains(message), "{d}");
    }
}

#[test]
fn missing_fields_are_reported_together_at_the_failing_constructor_exit() {
    let source = "struct Point {
    x:i64;
    z:i64;
    y:i64;
    new(flag:bool) {
        self.x=1;
        if flag { self.y=2; }
    }
}";
    let d = report("check", source, "E0414");
    assert_eq!(
        d["message"],
        "constructor for `Point` does not initialize fields `z`, `y` on every path"
    );
    let primary = &d["primary"]["location"];
    assert_eq!(primary["line"], 5);
    assert_eq!(primary["column"], 5);
    assert_eq!(d["secondary"].as_array().unwrap().len(), 2);
    for (i, name) in ["z", "y"].iter().enumerate() {
        let label = &d["secondary"][i];
        assert_eq!(label["location"]["line"], i + 3);
        assert!(
            label["message"]
                .as_str()
                .unwrap()
                .contains(&format!("self.{name}"))
        );
    }
    let source = "struct Point { x:i64; y:i64;
        new(flag:bool) {
            self.x=1;
            if flag { return; }
            self.y=2;
        }
    }";
    let d = report("check", source, "E0414");
    assert_eq!(
        d["message"],
        "constructor for `Point` does not initialize field `y` on every path"
    );
    assert_eq!(d["primary"]["location"]["line"], 4);
    assert_eq!(d["primary"]["location"]["column"], 23);
    report("check", &source.replace("return;", "self.y=3; return;"), "");
}

#[test]
fn premature_access_is_distinct_from_an_incomplete_exit_or_a_masked_value() {
    let d = report(
        "check",
        "struct Point { x:i64;
    new() { let a=self.x; self.x=1; }
}",
        "E0415",
    );
    assert_eq!(
        d["message"],
        "cannot read `self.x` before it is initialized"
    );
    assert_eq!(d["primary"]["location"]["column"], 19);
    assert_eq!(d["secondary"][0]["location"]["line"], 1);
    let d = report(
        "check",
        "struct A { n:i64; new(){inspect(self); self.n=1;} } fn inspect(a:A){}",
        "E0412",
    );
    assert!(d["message"].as_str().unwrap().contains("whole value"));
    let d = report("check", "fn main(){let a=1;let b=2;a:=b;}", "E0412");
    assert!(d["message"].as_str().unwrap().contains("`a`"), "{d}");
    assert!(
        d["primary"]["message"]
            .as_str()
            .unwrap()
            .contains("already initialized")
    );
    let d = report("check", "fn change(x:read i64){x=1;}", "E0501");
    assert!(d["message"].as_str().unwrap().contains("`x`"), "{d}");
    assert_eq!(d["secondary"][0]["message"], "`x` declared here");
}

fn assert_wait_help(diagnostic: &Value) {
    let help = diagnostic["suggestions"][0]["message"].as_str().unwrap();
    for detail in [".await", "async", "babi::spawn", "task handle"] {
        assert!(help.contains(detail), "{diagnostic}");
    }
}

#[test]
fn ordinary_future_join_reports_the_async_boundary() {
    for source in [
        "async fn answer()i64{return 42;}fn main()i64{return answer().join();}",
        "async fn answer(){}fn main(){let pending=answer();pending.join();}",
        "async fn completion(){}async fn bad(){completion().join();}fn main(){let work=bad();}",
        "struct Job{new(){}async fn run(self){}}fn main(){let job=Job::new();job.run().join();}",
    ] {
        let diagnostic = report("check", source, "E0303");
        let message = diagnostic["message"].as_str().unwrap();
        assert_wait_help(&diagnostic);
        for detail in ["Future", "join()"] {
            assert!(message.contains(detail), "{diagnostic}");
        }
    }
    let indirect = report(
        "check",
        "async fn answer()i64{return 42;}#(type:F)fn wait(f:retain F)i64{return f.join();}fn main()i64{return wait(answer());}",
        "E0305",
    );
    assert_wait_help(&indirect);
    assert!(
        indirect["message"]
            .as_str()
            .unwrap()
            .contains("Future has no `join()`")
    );
}

#[test]
fn synchronous_wait_explains_how_to_propagate_async() {
    let missing = report(
        "check",
        "async fn answer()i64{return 42;}fn direct()i64{return answer();}fn main()i64{return direct();}",
        "E0305",
    );
    let message = missing["message"].as_str().unwrap();
    assert_wait_help(&missing);
    for detail in ["Future", "i64"] {
        assert!(message.contains(detail), "{missing}");
    }

    let diagnostic = report(
        "check",
        "async fn answer()i64{return 42;}fn main()i64{return answer().await;}",
        "E0305",
    );
    let message = diagnostic["message"].as_str().unwrap();
    assert!(message.contains("async body"), "{diagnostic}");
    assert_wait_help(&diagnostic);
}

#[test]
fn guarantee_reports_non_boolean_and_proven_false_conditions() {
    report("check", "fn main(){guarantee(1);}", "E0305");
    report("check", "fn test(a:bool){guarantee(a||false);}", "");
    report(
        "check",
        "fn test(a:bool,b:bool){guarantee(!a);a=b;guarantee(a);}",
        "",
    );
    for source in [
        "fn main(){guarantee(false);}",
        "fn test(flag:bool){if flag {}else{guarantee(flag);}}",
        "fn test(i:usize){guarantee(i!=i);}",
        "fn test(f:bool){guarantee(!f);guarantee(f);}",
        "fn test(a:bool,b:bool){guarantee(!a);guarantee(!b);guarantee(a||b);}",
        "fn test(i:usize,j:usize){guarantee(i==j);guarantee(i!=j);}",
        "fn test(i:usize,j:usize){guarantee(i<j);guarantee(j<=i);}",
    ] {
        report("check", source, "E0418");
    }
    report("check", "const N:i64=3;fn main(){guarantee(N<2);}", "E0705");
}

#[test]
fn variant_bindings_require_a_positive_standalone_pattern() {
    for statement in [
        "if e is not E::X(x) {}",
        "if e is E::X(x) && x>1 {}",
        "process(x) if e is E::X(x);",
        "guarantee(e is E::X(x));",
        "let x=1 if e is E::Y;",
    ] {
        report(
            "check",
            &format!("enum E{{X(i64),Y}} fn f(e:E){{{statement}}}"),
            "E0102",
        );
    }
    for (text, code) in [
        ("enum E{X,Y} fn f(e:E){if e is X {}}", "E0305"),
        (
            "enum Other{Some(i64),None} fn f(e:Other){if e is Some(x){}}",
            "E0305",
        ),
        ("enum E{X(i64),Y} fn f(e:E){if e is E::X(x,y){}}", "E0305"),
        ("enum E{X(i64),Y} fn f(e:E){if e is E::X(x); x {}}", "E0301"),
        (
            "enum E{X(i64),Y} fn f(e:E){if e is E::X(x){}else{x+=1;}}",
            "E0201",
        ),
        (
            "enum E{X(i64),Y} fn f(e:E){if e is E::X(x){e=E::Y;}}",
            "E0408",
        ),
        (
            "enum E{X(i64),Y} fn f(e:read E){if e is E::X(x){x+=1;}}",
            "E0501",
        ),
        (
            "enum E{X(i64),Y} fn write(x:i64)bool{x+=1;return true;}fn f(e:E){if e is E::X(x); write(x){}}",
            "E0501",
        ),
    ] {
        report("check", text, code);
    }
}

#[test]
fn variant_facts_narrow_the_remaining_paths_and_expire_on_write() {
    report(
        "check",
        "enum E{X,Y,Z} fn f(e:E){return if e is E::X; return if e is E::Y;guarantee(e is not E::Z);}",
        "E0418",
    );
    report(
        "check",
        "enum E{X(i64),Y}fn f(e:E){let active=e is E::X;if active{guarantee(e is E::Y);}}",
        "E0418",
    );
    report(
        "check",
        "enum E{X,Y,Z} fn f(e:E){guarantee(e is E::Y); e=E::Z; guarantee(e is E::Z);}",
        "",
    );
    report("check", "fn f(a:bool){return if (a);}", "");
}
