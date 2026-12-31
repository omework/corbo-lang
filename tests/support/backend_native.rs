use super::*;

#[test]
fn native_cpp_address_bindings_are_constant_pointers_and_mutate_existing_payload() {
    let source = r#"fn main()i64{
        let value=1;
        unchecked {
            let pointer=addrof(value);
            @c++(includes={"stdint.h","type_traits"}) {
                static_assert(std::is_const_v<std::remove_reference_t<decltype((${pointer}))>>);
                static_assert(std::is_pointer_v<std::remove_cv_t<std::remove_reference_t<decltype((${pointer}))>>>);
                *static_cast<int64_t*>(${pointer})=42;
            }
        }
        return value;
    }"#;
    for optimized in [false, true] {
        let program = ready(source);
        assert!(
            program
                .backend()
                .unwrap()
                .emit_cpp()
                .contains("void* const __corbo_native_operand_")
        );
        let output = run_program(program, optimized);
        assert_eq!(output.status.code(), Some(42), "{output:?}");
    }
}

#[test]
fn native_cpp_pointer_copies_are_local_and_do_not_rebind_corbo_addresses() {
    let source = r#"fn main()i64{
        let first=1;let second=2;
        unchecked {
            let p=addrof(first);let q=addrof(second);
            @c++ { auto local=${p};local=${q};*static_cast<int64_t*>(local)=41; }
            @c++ { *static_cast<int64_t*>(${p})+=1; }
        }
        return first+second;
    }"#;
    assert_eq!(run(source).status.code(), Some(43));
}

#[test]
fn native_cpp_rebinding_a_corbo_pointer_is_a_native_compile_error() {
    let program = ready(
        "fn main(){let a=1;let b=2;unchecked{let p=addrof(a);let q=addrof(b);@c++ { ${p}=${q}; }}}",
    );
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corbo-native-pointer-diagnostic-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let cpp = dir.join("program.cpp");
    std::fs::write(&cpp, program.backend().unwrap().emit_cpp()).unwrap();
    let output = Command::new(std::env::var_os("CXX").unwrap_or("c++".into()))
        .args(["-std=c++17", "-fsyntax-only", "-I"])
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/native/runtime/include"))
        .arg(&cpp)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("const") || error.contains("read-only"),
        "{error}"
    );
    assert!(error.contains("__corbo_native_operand_"), "{error}");
}

#[test]
fn native_cpp_addresses_follow_partial_component_storage_and_restitution() {
    let source = "struct Data{a:i64;b:i64;new(){self.a=1;self.b=2;}}fn update(data:Data{a}){unchecked{let p=addrof(data.a);@c++ { *static_cast<int64_t*>(${p})=40; }}}fn main()i64{let data=Data::new();update(data);return data.a+data.b;}";
    assert_eq!(run(source).status.code(), Some(42));
}

#[test]
fn native_cpp_pointer_copies_keep_constness_and_calls_invalidate_scalar_facts() {
    let source = r#"fn update(value:bool){unchecked{let pointer=addrof(value);let copy=pointer;@c++(includes={"type_traits"}){static_assert(std::is_const_v<std::remove_reference_t<decltype((${copy}))>>);*static_cast<bool*>(${copy})=true;}}}fn main()i64{let flag=false;update(flag);if flag{return 42;}return 1;}"#;
    for optimized in [false, true] {
        assert_eq!(
            run_program(ready(source), optimized).status.code(),
            Some(42)
        );
    }
}

#[test]
fn native_scopes_use_the_planned_workspace_per_visit() {
    let source = r#"
        #(datastack:region_size=4K)
        fn main() i64 {
            let n = 0;
            unchecked {
                while n < 3 {
                    let p = addrof(n);
                    @c++ {
                        auto attached = corbo::Runtime::attach(&runtime.context);
                        auto shared = corbo::runtime.current();
                        if (shared.context.workspace != stack || shared.context.region_size != 4096 ||
                            shared.context.config != runtime.context.config) std::abort();
                        auto v = corbo::runtime.create<corbo::Vector<int64_t>>();
                        if (v.capacity() != 512 || v.binding().stack != stack) std::abort();
                        if (attached.context.execution || attached.context.region_size != 4096 ||
                            attached.context.workspace != stack) std::abort();
                        auto a = attached.reserve(64, 8);
                        *static_cast<int64_t*>(${p}) += 1;
                    }
                }
            }
            return n;
        }
    "#;
    let program = ready(source);
    let count = program
        .memory()
        .unwrap()
        .bodies()
        .flat_map(|plan| &plan.blocks)
        .flat_map(|block| &block.instructions)
        .filter(|i| {
            matches!(
                i.mutation,
                Some(memory::MemoryScopeMutation::NativeScope { .. })
            )
        })
        .count();
    assert_eq!(count, 1);
    let cpp = program.backend().unwrap().emit_cpp();
    assert_eq!(cpp.matches("::corbo::NativeScope native_scope(").count(), 1);
    assert_eq!(run_program(program, true).status.code(), Some(3));
}

#[test]
fn native_local_cleanup_precedes_reclamation_on_the_current_workspace() {
    let source = r#"
        fn main() i64 {
            let count = 0;
            unchecked {
                let p = addrof(count);
                @c++ {
                    auto* s = runtime.context.workspace;
                    const auto before = corbo_stack_info(s);
                    const auto page = before.page_size;
                    runtime.set_reclaim_threshold(2 * page);
                    auto make = [&]() noexcept {
                        auto init = [](CorboBinding b) noexcept {
                            auto* ptr = corbo_address_access(b.stack, b.address, 0, 1, 1);
                            *static_cast<uint8_t*>(ptr) = 21;
                        };
                        auto finish = [&](CorboBinding b) noexcept {
                            auto* ptr = corbo_address_read(b.stack, b.address, 0, 1, 1);
                            *static_cast<int64_t*>(${p}) += *static_cast<const uint8_t*>(ptr);
                        };
                        auto item = runtime.create(page, page, 0, init, finish);
                        if (item.binding().stack != s) std::abort();
                    };
                    make();
                    const auto batched = corbo_stack_info(s);
                    if (batched.cursor != before.cursor || batched.live_slots != before.live_slots ||
                        batched.committed_bytes != before.committed_bytes + page) std::abort();
                    runtime.set_reclaim_threshold(0);
                    if (corbo_stack_info(s).committed_bytes != before.committed_bytes) std::abort();
                    make();
                    const auto now = corbo_stack_info(s);
                    if (now.cursor != before.cursor || now.committed_bytes != before.committed_bytes)
                        std::abort();
                }
            }
            return count;
        }
    "#;
    for optimized in [false, true] {
        let program = ready(source);
        let cpp = program.backend().unwrap().emit_cpp();
        assert!(!cpp.contains("corbo_stack_reclaim(stack);"));
        let output = run_program(program, optimized);
        assert_eq!(output.status.code(), Some(42), "{output:?}");
    }
}

#[test]
fn host_boot_preserves_the_supplied_entry_workspace_across_repeated_calls() {
    let source = r#"
        #(datastack:region_size=4K)
        fn main() i64 {
            let n = 0;
            unchecked {
                let p = addrof(n);
                @c++ {
                    auto value = corbo::runtime.create<int64_t>(41);
                    if (value.binding().stack != stack || corbo::runtime.stack() != stack ||
                        runtime.context.config->worker_count != 3 ||
                        runtime.context.region_size != 4096 || runtime.context.execution)
                        std::abort();
                    value.store(value.load() + 1);
                    *static_cast<int64_t*>(${p}) = value.load();
                }
            }
            return n;
        }
    "#;
    let cpp = ready(source).backend().unwrap().emit_cpp();
    let host = format!(
        r#"
#define CORBO_NO_MAIN
{cpp}
#include <cassert>
int main() {{
    corbo::runtime.boot({{CORBO_RUNTIME_ABI_VERSION, 3, 1 << 20}}, 1024);
    auto* home = corbo::runtime.stack();
    auto* other = corbo_stack_open(1 << 20);
    for (int i = 0; i < 2; ++i) {{
        assert(corbo_entry(other) == 42);
        assert(corbo_stack_info(other).cursor == 0);
        assert(corbo::runtime.stack() == home);
        assert(corbo::runtime.current().context.region_size == 1024);
    }}
    corbo_stack_close(other);
    corbo::runtime.shutdown();
}}
"#
    );
    for output in native_runs(&host, &["host"]) {
        assert!(output.status.success(), "{output:?}");
    }
}
