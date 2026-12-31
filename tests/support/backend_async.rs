use super::*;

#[test]
fn generated_future_callbacks_resume_yields_and_take_the_original_result_binding() {
    let p = ready(
        r#"async fn value()i64{
            let n=1;
            unchecked { @c++ {
                if (!runtime.context.execution || runtime.context.workspace != stack)
                    std::abort();
                auto local = runtime.reserve(64, 8);
            } }
            yield;
            n+=2;
            yield;
            unchecked { @c++ {
                if (!runtime.context.execution || runtime.context.workspace != stack)
                    std::abort();
            } }
            return n;
        }
        fn main(){let future=value();}"#,
    );
    let (index, f) = p
        .backend()
        .unwrap()
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.deferred.is_some())
        .unwrap();
    assert!(f.requirements.is_empty());
    let source = format!(
        r#"
#include <cassert>
#define CORBO_NO_MAIN
{cpp}
int main() noexcept {{
 using namespace corbo_generated;
 auto* stack=corbo_stack_open(1024*1024);deferred_runtime=corbo_runtime_open(CorboRuntimeConfig{{CORBO_RUNTIME_ABI_VERSION,1,1024*1024}});
 Ref frame,output;reserve(stack,frame,{frame_size}ULL,{frame_align}ULL,0);reserve(stack,output,{size}ULL,{align}ULL,0);
 create_deferred{index}(stack,frame,output,nullptr,0,true);
 auto* control=deferred_control(stack,frame);assert(control->pc==0);
 auto task=control->task;CorboTaskResult result{{}};corbo_task_block_on(task,&result);
 assert(result.stack==stack);assert(result.address.stack==output.address.stack && result.address.slot==output.address.slot);
 release(stack,frame);assert(load(stack,output,K{{64,1}})==3);
 corbo_runtime_close(deferred_runtime);deferred_runtime=nullptr;
 assert(load(stack,output,K{{64,1}})==3);release(stack,output);assert(corbo_stack_info(stack).live_slots==0);corbo_stack_close(stack);
}}
"#,
        cpp = p.backend().unwrap().emit_cpp(),
        frame_size = f.deferred.as_ref().unwrap().frame.size,
        frame_align = f.deferred.as_ref().unwrap().frame.align,
        size = f.return_layout.size,
        align = f.return_layout.align
    );
    for result in native_runs(&source, &["normal"]) {
        assert!(result.status.success(), "{result:?}");
    }
}

#[test]
fn generated_await_drives_a_child_and_keeps_each_result_in_saved_storage() {
    for code in [
        "struct Token:scope{n:i64;new(){self.n=7;}}async fn child()scope Token{yield;return Token::new();}async fn parent()i64{let t=child().await;let n=t.n;return n;}fn main(){let future=parent();}",
        "async fn child(n:i64)i64{yield;return n+1;}async fn parent()i64{let result=child(6).await;return result;}fn main(){let future=parent();}",
        "async fn child(n:i64)i64{n+=3;yield;let result=n;return result;}async fn parent()i64{let n=2;return n+child(n).await;}fn main(){let future=parent();}",
        "async fn child(flag:bool)i64{let first=3;let second=7;yield;if flag{return first;}return second;}async fn parent()i64{return child(false).await;}fn main(){let future=parent();}",
        "async fn child(flag:bool)i64{let first=7;let second=3;yield;if flag{return first;}return second;}async fn parent()i64{return child(true).await;}fn main(){let future=parent();}",
        "async fn child(flag:bool)i64{let first=3;let second=7;yield;if flag{return first;}return second;}fn factory()child{return child(false);}async fn parent()i64{return factory().await;}fn main(){let future=parent();}",
    ] {
        let p = ready(code);
        let declaration = p
            .symbols()
            .symbol(p.symbols().lookup(p.root_scope(), "parent").unwrap())
            .unwrap()
            .declaration;
        let (index, f) = p
            .backend()
            .unwrap()
            .functions
            .iter()
            .enumerate()
            .find(|(_, f)| f.key.declaration == declaration)
            .unwrap();
        let plan = p.memory().unwrap().body(&f.key).unwrap();
        let mut allocation = String::new();
        let mut release = String::new();
        for (i, id) in f.requirements.iter().enumerate() {
            let r = &plan.reservations[*id];
            allocation.push_str(&format!(
                "reserve(stack,supplied[{i}],{}ULL,{}ULL,{}ULL);",
                r.size.fixed().unwrap(),
                r.alignment,
                r.forbidden_tail
            ));
            release = format!("release(stack,supplied[{i}]);{release}");
        }
        let source = format!(
            r#"
#include <cassert>
#define CORBO_NO_MAIN
{cpp}
int main() noexcept {{
 using namespace corbo_generated;
 auto* stack=corbo_stack_open(1024*1024);deferred_runtime=corbo_runtime_open(CorboRuntimeConfig{{CORBO_RUNTIME_ABI_VERSION,1,1024*1024}});
 Ref frame,output,supplied[{requirements}]{{}};reserve(stack,frame,{frame_size}ULL,{frame_align}ULL,0);reserve(stack,output,{size}ULL,{align}ULL,0);{allocation}
 create_deferred{index}(stack,frame,output,supplied,0,true);
 auto task=deferred_control(stack,frame)->task;CorboTaskResult result{{}};corbo_task_block_on(task,&result);
 Ref selected{{result.address,0,false,static_cast<unsigned char*>(corbo_address_pointer(result.stack,result.address,0,8,8))}};selected.home=result.stack;
 assert(load(stack,selected,K{{64,1}})==7);release(stack,frame);assert(load(stack,selected,K{{64,1}})==7);
 corbo_runtime_close(deferred_runtime);deferred_runtime=nullptr;{release}release(stack,output);assert(corbo_stack_info(stack).live_slots==0);corbo_stack_close(stack);
}}
"#,
            cpp = p.backend().unwrap().emit_cpp(),
            requirements = f.requirements.len().max(1),
            frame_size = f.deferred.as_ref().unwrap().frame.size,
            frame_align = f.deferred.as_ref().unwrap().frame.align,
            size = f.return_layout.size,
            align = f.return_layout.align
        );
        for result in native_runs(&source, &["normal"]) {
            assert!(result.status.success(), "{code}: {result:?}");
        }
    }
}

#[test]
fn unstarted_future_finalizes_retained_capture_once_after_field_restitution() {
    assert_trace(
        "struct Data{
            counter:i64;
            new(counter:i64){self.counter=counter;}
            fn clean(self){self.counter+=1;mark(self.counter);}
        }
        async fn work(value:retain Data){mark(99);yield;}
        fn main()i64{
            let n=0;
            {let data=Data::new(n);{let temp:=data.counter;temp+=1;}let future=work(data);}
            mark(3);
            return n;
        }",
        0,
        &[2, 3],
    );
}

#[test]
fn suspended_parent_cancels_child_and_cleans_retained_non_send_capture_once() {
    let p = traced_program(
        "struct Data:!send{counter:i64;new(counter:i64){self.counter=counter;}fn clean(self){self.counter+=1;mark(self.counter);}}async fn child(value:retain Data){yield;}async fn parent(value:retain Data){child(value).await;}fn main(){let n=0;let value=Data::new(n);let future=parent(value);}",
    );
    let info = p.backend().unwrap();
    let memory = p.memory().unwrap();
    let declaration = p
        .symbols()
        .symbol(p.symbols().lookup(p.root_scope(), "parent").unwrap())
        .unwrap()
        .declaration;
    let (parent, f) = info
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.key.declaration == declaration)
        .unwrap();
    assert!(!f.deferred.as_ref().unwrap().is_send);
    let data = p
        .type_of_symbol(p.symbols().lookup(p.root_scope(), "Data").unwrap())
        .unwrap();
    let data_layout = memory.layouts.get(data).unwrap();
    let (constructor, ctor) = info
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| {
            p.node(f.key.declaration)
                .unwrap()
                .as_any()
                .is::<ast::ConstructorDefinition>()
        })
        .unwrap();
    assert!(ctor.requirements.is_empty() && ctor.cleanup_inputs.is_empty());
    let plan = memory.body(&f.key).unwrap();
    let mut allocation = String::new();
    let mut release = String::new();
    for (i, id) in f.requirements.iter().enumerate() {
        let r = &plan.reservations[*id];
        allocation.push_str(&format!(
            "reserve(stack,supplied[{i}],{}ULL,{}ULL,{}ULL);",
            r.size.fixed().unwrap(),
            r.alignment,
            r.forbidden_tail
        ));
        release = format!("release(stack,supplied[{i}]);{release}");
    }
    let cell = &f.deferred.as_ref().unwrap().captures[0];
    let source = format!(
        r#"
#include <cassert>
#include <new>
#include <cstring>
#define CORBO_NO_MAIN
{cpp}
struct Root{{CorboTask child;bool cancel;}};
static CorboPoll root_poll(void* raw,CorboContext* ctx){{
 auto* r=static_cast<Root*>(corbo_address_access(ctx->frame_stack,ctx->frame,0,sizeof(Root),alignof(Root)));assert(r==raw);
 auto status=corbo_task_poll_child(r->child,ctx);
 if(status!=CORBO_READY){{if(!r->cancel)return CORBO_PENDING;corbo_task_drop(r->child);}}
 else{{CorboTaskResult ignored{{}};assert(corbo_task_take(r->child,&ignored));}}
 r->child={{}};return CORBO_READY;
}}
static void root_take(void*,CorboContext*,CorboTaskResult*){{}}
static void root_drop(void* raw,CorboContext*,CorboDropReason){{static_cast<Root*>(raw)->~Root();}}
int main(int argc,char**argv) noexcept {{
 using namespace corbo_generated;(void)argc;
 auto* stack=corbo_stack_open(1024*1024);deferred_runtime=corbo_runtime_open(CorboRuntimeConfig{{CORBO_RUNTIME_ABI_VERSION,1,1024*1024}});
 Ref count,data,frame,supplied[{requirements}]{{}};reserve(stack,count,8,8,0);store(stack,count,K{{64,1}},0);reserve(stack,data,{data_size},8,0);(void)f{constructor}(stack,data,count,argument_payload(count),0);
 reserve(stack,frame,{frame_size}ULL,{frame_align}ULL,0);{allocation}
 bind_cell(stack,frame,Cell{{{key},{offset},{data_size},8}},data);
 create_deferred{parent}(stack,frame,Ref{{}},supplied,0,false);
 auto task=deferred_control(stack,frame)->task;
 auto root_address=corbo_stack_reserve(stack,sizeof(Root),alignof(Root),0);::new(corbo_address_access(stack,root_address,0,sizeof(Root),alignof(Root)))Root{{task,!std::strcmp(argv[1],"cancel")}};
 auto root=corbo_task_create(deferred_runtime,stack,root_address,CorboTaskCallbacks{{root_poll,root_take,root_drop}},CorboTaskOptions{{0,1}});CorboTaskResult result{{}};corbo_task_block_on(root,&result);
 assert(load(stack,count,K{{64,1}})==0);release(stack,frame);{release}release(stack,data);release(stack,count);corbo_runtime_close(deferred_runtime);deferred_runtime=nullptr;assert(corbo_stack_info(stack).live_slots==0);corbo_stack_close(stack);
}}
"#,
        cpp = info.emit_cpp(),
        requirements = f.requirements.len().max(1),
        data_size = data_layout.layout.size,
        frame_size = f.deferred.as_ref().unwrap().frame.size,
        frame_align = f.deferred.as_ref().unwrap().frame.align,
        key = cell.ty.index() + 1,
        offset = cell.offset
    );
    for result in native_runs(&source, &["normal", "cancel"]) {
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, [1]);
    }
}

#[test]
fn loop_visits_create_and_drop_distinct_lazy_future_instances() {
    let result = run(
        "async fn value()i64{yield;return 7;}fn main(){let i=0;while i<3{let future=value();i+=1;}}",
    );
    assert!(result.status.success(), "{result:?}");
}

#[test]
fn async_constant_results_preserve_owned_scalars_and_read_text_after_workspace_cleanup() {
    // The entire constant model remains provisional and to be challenged.
    for (code, text) in [
        (
            "const N:i64=9;async fn value()i64{return N;}fn main(){let future=value();}",
            false,
        ),
        (
            "const TEXT:str=\"hello\";async fn value()str{return TEXT;}fn main(){let future=value();}",
            true,
        ),
    ] {
        let p = ready(code);
        let info = p.backend().unwrap();
        let (index, f) = info
            .functions
            .iter()
            .enumerate()
            .find(|(_, f)| f.deferred.is_some())
            .unwrap();
        assert!(f.requirements.is_empty());
        let check = if text {
            "assert(result.stack && !result.is_constant);Ref value{result.address,0,false,static_cast<unsigned char*>(corbo_address_pointer(result.stack,result.address,0,16,8))};value.home=result.stack;assert(string_equal(stack,value,reinterpret_cast<const unsigned char*>(\"hello\"),5));"
        } else {
            "assert(result.stack==stack && !result.is_constant);assert(result.address.slot==output.address.slot);assert(load(stack,output,K{64,1})==9);"
        };
        let source = format!(
            r#"
#include <cassert>
#define CORBO_NO_MAIN
{cpp}
int main() noexcept {{using namespace corbo_generated;auto* stack=corbo_stack_open(1024*1024);deferred_runtime=corbo_runtime_open(CorboRuntimeConfig{{CORBO_RUNTIME_ABI_VERSION,1,1024*1024}});Ref frame,output;reserve(stack,frame,{frame_size}ULL,{frame_align}ULL,0);reserve(stack,output,{size}ULL,{align}ULL,0);create_deferred{index}(stack,frame,output,nullptr,0,true);CorboTaskResult result{{}};corbo_task_block_on(deferred_control(stack,frame)->task,&result);release(stack,frame);corbo_runtime_close(deferred_runtime);deferred_runtime=nullptr;{check}release(stack,output);assert(corbo_stack_info(stack).live_slots==0);corbo_stack_close(stack);}}
"#,
            cpp = info.emit_cpp(),
            frame_size = f.deferred.as_ref().unwrap().frame.size,
            frame_align = f.deferred.as_ref().unwrap().frame.align,
            size = f.return_layout.size,
            align = f.return_layout.align
        );
        for result in native_runs(&source, &["normal"]) {
            assert!(result.status.success(), "{code}: {result:?}");
        }
    }
}

#[test]
fn generic_async_methods_reuse_captured_receiver_and_concrete_signatures() {
    let p = ready(
        "struct Data{value:i64;new(){self.value=4;}#(type:T is i64)async fn inc(self,delta:T)i64{self.value+=delta;yield;let result=self.value;return result;}}fn main(){let data=Data::new();let future=data.inc(2);}",
    );
    let info = p.backend().unwrap();
    let (index, f) = info
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.deferred.is_some())
        .unwrap();
    let deferred = f.deferred.as_ref().unwrap();
    assert!(!f.key.arguments.is_empty());
    assert!(f.requirements.is_empty());
    assert_eq!(deferred.captures.len(), 2);
    let (constructor, _) = info
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| {
            p.node(f.key.declaration)
                .unwrap()
                .as_any()
                .is::<ast::ConstructorDefinition>()
        })
        .unwrap();
    let cell = &deferred.captures[0];
    let delta = &deferred.captures[1];
    let data = p.memory().unwrap().layouts.get(cell.ty).unwrap();
    let value = data.fields.values().next().unwrap();
    let source = format!(
        r#"
#include <cassert>
#define CORBO_NO_MAIN
{cpp}
int main() noexcept {{using namespace corbo_generated;auto* stack=corbo_stack_open(1024*1024);deferred_runtime=corbo_runtime_open(CorboRuntimeConfig{{CORBO_RUNTIME_ABI_VERSION,1,1024*1024}});
Ref frame,output,data,delta;reserve(stack,data,{data_size},8,0);(void)f{constructor}(stack,data,0);reserve(stack,delta,8,8,0);store(stack,delta,K{{64,1}},2);reserve(stack,frame,{frame_size}ULL,{frame_align}ULL,0);reserve(stack,output,{size}ULL,{align}ULL,0);auto receiver=data;auto argument=delta;
bind_cell(stack,frame,Cell{{{key},{offset},{data_size},8}},receiver);bind_cell(stack,frame,Cell{{{delta_key},{delta_offset},8,8}},argument);
create_deferred{index}(stack,frame,output,nullptr,0,true);CorboTaskResult result{{}};corbo_task_block_on(deferred_control(stack,frame)->task,&result);assert(result.stack==stack);assert(load(stack,output,K{{64,1}})==6);assert(load(stack,component(stack,data,Cell{{{value_key},{value_offset},8,8}}),K{{64,1}})==6);
release(stack,frame);release(stack,output);release(stack,delta);release(stack,data);corbo_runtime_close(deferred_runtime);deferred_runtime=nullptr;assert(corbo_stack_info(stack).live_slots==0);corbo_stack_close(stack);}}
"#,
        cpp = info.emit_cpp(),
        frame_size = deferred.frame.size,
        frame_align = deferred.frame.align,
        size = f.return_layout.size,
        align = f.return_layout.align,
        data_size = data.layout.size,
        key = cell.ty.index() + 1,
        offset = cell.offset,
        delta_key = delta.ty.index() + 1,
        delta_offset = delta.offset,
        value_key = value.ty.index() + 1,
        value_offset = value.offset
    );
    for result in native_runs(&source, &["normal"]) {
        assert!(result.status.success(), "{result:?}");
    }
}

#[test]
fn async_return_choices_use_separate_caller_reserved_slots_outside_the_state() {
    let p = ready(
        "async fn choose(flag:bool)i64{let first=11;let second=29;yield;if flag{return first;}return second;}fn main(){let future=choose(true);}",
    );
    let info = p.backend().unwrap();
    let (index, f) = info
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.deferred.is_some())
        .unwrap();
    let deferred = f.deferred.as_ref().unwrap();
    assert_eq!(f.requirements.len(), 1);
    let r = &f.requirement_resources[0];
    let backend::CallbackSize::Fixed(extra_size) = r.size else {
        panic!("concrete scalar slot")
    };
    let cell = &deferred.captures[0];
    let source = format!(
        r#"
#include <cassert>
#define CORBO_NO_MAIN
{cpp}
int main() noexcept {{using namespace corbo_generated;
 auto* stack=corbo_stack_open(1024*1024);deferred_runtime=corbo_runtime_open(CorboRuntimeConfig{{CORBO_RUNTIME_ABI_VERSION,1,1024*1024}});
 for(unsigned flag=0;flag!=2;++flag){{
 Ref frame,output,argument,supplied[1]{{}};reserve(stack,argument,1,1,0);store(stack,argument,K{{8,3}},flag);
 reserve(stack,frame,{frame_size}ULL,{frame_align}ULL,0);reserve(stack,output,{size}ULL,{align}ULL,0);reserve(stack,supplied[0],{extra_size}ULL,{extra_align}ULL,0);
 bind_cell(stack,frame,Cell{{{key},{offset},1,1}},argument);create_deferred{index}(stack,frame,output,supplied,0,true);
 CorboTaskResult result{{}};corbo_task_block_on(deferred_control(stack,frame)->task,&result);
 assert(result.stack==stack && !result.is_constant);assert(result.address.slot==output.address.slot || result.address.slot==supplied[0].address.slot);
 assert(result.address.slot!=frame.address.slot);Ref selected{{result.address,0,false,static_cast<unsigned char*>(corbo_address_pointer(result.stack,result.address,0,8,8))}};selected.home=result.stack;
 release(stack,frame);assert(load(stack,selected,K{{64,1}})==(flag ? 11U : 29U));
 release(stack,supplied[0]);release(stack,output);release(stack,argument);
 }}
 corbo_runtime_close(deferred_runtime);deferred_runtime=nullptr;assert(corbo_stack_info(stack).live_slots==0);corbo_stack_close(stack);
}}
"#,
        cpp = info.emit_cpp(),
        frame_size = deferred.frame.size,
        frame_align = deferred.frame.align,
        size = f.return_layout.size,
        align = f.return_layout.align,
        extra_align = r.alignment,
        key = cell.ty.index() + 1,
        offset = cell.offset
    );
    for result in native_runs(&source, &["normal"]) {
        assert!(result.status.success(), "{result:?}");
    }
}

#[test]
fn async_callable_adapter_initializes_arguments_and_keeps_saved_sendness() {
    let p = ready("async fn value(n:i64)i64{return n+1;}fn main(){let f=value;let future=f(7);}");
    let info = p.backend().unwrap();
    let (index, f) = info
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.deferred.is_some())
        .unwrap();
    let deferred = f.deferred.as_ref().unwrap();
    assert!(deferred.is_send);
    assert!(f.requirements.is_empty());
    assert!(f.cleanup_inputs.is_empty());
    let source = format!(
        r#"
#include <cassert>
#define CORBO_NO_MAIN
{cpp}
int main() noexcept {{using namespace corbo_generated;auto* stack=corbo_stack_open(1024*1024);deferred_runtime=corbo_runtime_open(CorboRuntimeConfig{{CORBO_RUNTIME_ABI_VERSION,1,1024*1024}});
Ref frame,output,args[1]{{}};reserve(stack,frame,{frame_size}ULL,{frame_align}ULL,0);reserve(stack,output,8,8,0);reserve(stack,args[0],8,8,0);store(stack,args[0],K{{64,1}},7);
bind_cell(stack,frame,Cell{{0,8,8,8}},output);uint64_t pc=0;auto future=invoke{index}(stack,frame,Ref{{}},args,nullptr,0,pc);assert(pc==0);auto* control=deferred_control(stack,future);assert(control->pc==0);
CorboTaskResult result{{}};corbo_task_block_on(control->task,&result);assert(result.address.slot==output.address.slot);assert(load(stack,output,K{{64,1}})==8);release(stack,frame);release(stack,output);release(stack,args[0]);corbo_runtime_close(deferred_runtime);deferred_runtime=nullptr;assert(corbo_stack_info(stack).live_slots==0);corbo_stack_close(stack);
}}
"#,
        cpp = info.emit_cpp(),
        frame_size = deferred.frame.size,
        frame_align = deferred.frame.align
    );
    for result in native_runs(&source, &["normal"]) {
        assert!(result.status.success(), "{result:?}");
    }
}

// The source defines both construction and nested invocation. The native driver
// supplies only the std executor boundary, driving the emitted outer callbacks.
fn drive_source_body(code: &str, body: &str, check: &str) {
    let p = ready(code);
    let declaration = p
        .symbols()
        .symbol(p.symbols().lookup(p.root_scope(), body).unwrap())
        .unwrap()
        .declaration;
    let info = p.backend().unwrap();
    let (index, f) = info
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.key.declaration == declaration)
        .unwrap();
    assert!(f.deferred.as_ref().unwrap().captures.is_empty());
    let mut allocation = String::new();
    let mut release = String::new();
    for r in &f.requirement_resources {
        let backend::CallbackSize::Fixed(size) = r.size else {
            panic!("fixed test resources")
        };
        allocation += &format!(
            "reserve(stack,supplied[{}],{size}ULL,{}ULL,{}ULL);",
            r.id, r.alignment, r.tail
        );
        release = format!("release(stack,supplied[{}]);{release}", r.id);
    }
    let source = format!(
        r#"
#include <cassert>
#define CORBO_NO_MAIN
{cpp}
int main() noexcept {{using namespace corbo_generated;auto* stack=corbo_stack_open(1024*1024);deferred_runtime=corbo_runtime_open(CorboRuntimeConfig{{CORBO_RUNTIME_ABI_VERSION,1,1024*1024}});
Ref frame,output,supplied[{count}]{{}};reserve(stack,frame,{frame_size}ULL,{frame_align}ULL,0);reserve(stack,output,{size}ULL,{align}ULL,0);{allocation}
create_deferred{index}(stack,frame,output,supplied,0,true);CorboTaskResult result{{}};corbo_task_block_on(deferred_control(stack,frame)->task,&result);
release(stack,frame);corbo_runtime_close(deferred_runtime);deferred_runtime=nullptr;{check}{release}release(stack,output);assert(corbo_stack_info(stack).live_slots==0);corbo_stack_close(stack);}}
"#,
        cpp = info.emit_cpp(),
        count = f.requirements.len().max(1),
        frame_size = f.deferred.as_ref().unwrap().frame.size,
        frame_align = f.deferred.as_ref().unwrap().frame.align,
        size = f.return_layout.size,
        align = f.return_layout.align
    );
    for result in native_runs(&source, &["normal"]) {
        assert!(result.status.success(), "{code}: {result:?}");
    }
    let dropped = run_program(p, false);
    assert!(dropped.status.success(), "unstarted: {code}: {dropped:?}");
}

#[test]
fn local_await_restitutes_non_send_state_without_launching_it() {
    let source = "
        struct Local: !send {value:i64; new(){self.value=41;}}
        async fn task(input:Local){yield;input.value+=1;}
        async fn parent()i64{
            let local=Local::new();
            task(local).await;
            let status=local.value;
            return status;
        }
        fn main(){let pending=parent();}";
    drive_source_body(source, "parent", "assert(load(stack,output,K{64,1})==42);");
}

#[test]
fn async_captured_input_requirements_are_reserved_before_creation_and_survive_await() {
    let code = "struct Leaf{n:i64;new(){self.n=9;}}struct Data{leaf:Leaf;new(){self.leaf=Leaf::new();}async fn replace(self){self.leaf=Leaf::new();yield;self.leaf.n+=1;}}async fn parent()i64{let data=Data::new();data.replace().await;yield;let result=data.leaf.n;return result;}fn main(){let future=parent();}";
    drive_source_body(code, "parent", "assert(load(stack,output,K{64,1})==10);");
}

#[test]
fn async_scalar_constant_capture_returns_owned_storage_after_all_frames_end() {
    // The entire constant model remains provisional and to be challenged.
    let code = "const N:i64=7;async fn child(n:read i64)i64 from n {yield;return n;}async fn parent()i64{return child(N).await;}fn main(){let future=parent();}";
    drive_source_body(
        code,
        "parent",
        "assert(result.stack==stack && !result.is_constant);Ref value{result.address,0,false,static_cast<unsigned char*>(corbo_address_pointer(result.stack,result.address,0,8,8))};value.home=result.stack;assert(load(stack,value,K{64,1})==7);",
    );
}

#[test]
fn async_constant_captures_preserve_typed_bits_and_program_lifetime_text() {
    for (code, check) in [
        (
            "const N:u8=255;async fn child(n:read u8)u8 from n {yield;return n;}async fn parent()u8{return child(N).await;}fn main(){let future=parent();}",
            "assert(result.stack==stack && !result.is_constant);Ref value{result.address,0,false,static_cast<unsigned char*>(corbo_address_pointer(result.stack,result.address,0,1,1))};value.home=result.stack;assert(load(stack,value,K{8,0})==255);",
        ),
        (
            "const N:bool=true;async fn child(n:read bool)bool from n {yield;return n;}async fn parent()bool{return child(N).await;}fn main(){let future=parent();}",
            "assert(result.stack==stack && !result.is_constant);Ref value{result.address,0,false,static_cast<unsigned char*>(corbo_address_pointer(result.stack,result.address,0,1,1))};value.home=result.stack;assert(load(stack,value,K{8,3})==1);",
        ),
        (
            "const N:f64=1.5;async fn child(n:read f64)f64 from n {yield;return n;}async fn parent()f64{return child(N).await;}fn main(){let future=parent();}",
            "assert(result.stack==stack && !result.is_constant);Ref value{result.address,0,false,static_cast<unsigned char*>(corbo_address_pointer(result.stack,result.address,0,8,8))};value.home=result.stack;assert(decode<double>(load(stack,value,K{64,2}))==1.5);",
        ),
        (
            "const N:str=\"hello\";async fn child(n:read str)str from n {yield;return n;}async fn parent()str{return child(N).await;}fn main(){let future=parent();}",
            "assert(result.stack && !result.is_constant);Ref value{result.address,0,false,static_cast<unsigned char*>(corbo_address_pointer(result.stack,result.address,0,16,8))};value.home=result.stack;assert(string_equal(stack,value,reinterpret_cast<const unsigned char*>(\"hello\"),5));",
        ),
    ] {
        drive_source_body(code, "parent", check);
    }
}

#[test]
fn async_input_replacement_keeps_its_bounded_storage_after_completion_and_cancellation() {
    let p = ready(
        "struct Leaf{n:i64;new(n:i64){self.n=n;}}struct Data{leaf:Leaf;new(){self.leaf=Leaf::new(1);}async fn replace(self){self.leaf=Leaf::new(9);yield;}}fn main()i64{let data=Data::new();{let future=data.replace();}let n=data.leaf.n;return n;}",
    );
    let info = p.backend().unwrap();
    let (index, f) = info
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.deferred.is_some())
        .unwrap();
    let deferred = f.deferred.as_ref().unwrap();
    let capture = &deferred.captures[0];
    assert!(!f.requirements.is_empty());
    let data = p.memory().unwrap().layouts.get(capture.ty).unwrap();
    let leaf = data.fields.values().next().unwrap();
    let leaf_layout = p.memory().unwrap().layouts.get(leaf.ty).unwrap();
    let number = leaf_layout.fields.values().next().unwrap();
    let constructor = info
        .functions
        .iter()
        .position(|f| {
            p.node(f.key.declaration)
                .unwrap()
                .as_any()
                .is::<ast::ConstructorDefinition>()
                && p.ownership()
                    .unwrap()
                    .effects()
                    .get(&f.key)
                    .unwrap()
                    .return_type
                    == capture.ty
        })
        .unwrap();
    let mut allocation = String::new();
    let mut release = String::new();
    for r in &f.requirement_resources {
        let backend::CallbackSize::Fixed(size) = r.size else {
            panic!("fixed replacement resources")
        };
        allocation += &format!(
            "reserve(stack,supplied[{}],{size}ULL,{}ULL,{}ULL);",
            r.id, r.alignment, r.tail
        );
        release = format!("release(stack,supplied[{}]);{release}", r.id);
    }
    let source = format!(
        r#"
#include <cassert>
#define CORBO_NO_MAIN
{cpp}
struct Root{{CorboTask child;}};
static CorboPoll root_poll(void* raw,CorboContext* ctx){{auto* root=static_cast<Root*>(corbo_address_access(ctx->frame_stack,ctx->frame,0,sizeof(Root),alignof(Root)));assert(root==raw);assert(corbo_task_poll_child(root->child,ctx)==CORBO_PENDING);corbo_task_drop(root->child);root->child={{}};return CORBO_READY;}}
static void root_take(void*,CorboContext*,CorboTaskResult*){{}}
static void root_drop(void* raw,CorboContext*,CorboDropReason){{static_cast<Root*>(raw)->~Root();}}
int main(int argc,char** argv) noexcept {{using namespace corbo_generated;bool lazy=argc>1 && std::strcmp(argv[1],"lazy")==0;bool cancel=argc>1 && std::strcmp(argv[1],"cancel")==0;auto* stack=corbo_stack_open(1024*1024);deferred_runtime=corbo_runtime_open(CorboRuntimeConfig{{CORBO_RUNTIME_ABI_VERSION,1,1024*1024}});
Ref frame,data,supplied[{count}]{{}};reserve(stack,data,{data_size},8,0);(void)f{constructor}(stack,data,0);{allocation}reserve(stack,frame,{frame_size}ULL,{frame_align}ULL,0);
auto receiver=data;bind_cell(stack,frame,Cell{{{capture_key},{capture_offset},{data_size},8}},receiver);create_deferred{index}(stack,frame,Ref{{}},supplied,0,true);auto* control=deferred_control(stack,frame);
if(lazy)drop_deferred(stack,frame);else if(cancel){{auto root_address=corbo_stack_reserve(stack,sizeof(Root),alignof(Root),0);::new(corbo_address_access(stack,root_address,0,sizeof(Root),alignof(Root)))Root{{control->task}};auto root=corbo_task_create(deferred_runtime,stack,root_address,CorboTaskCallbacks{{root_poll,root_take,root_drop}},CorboTaskOptions{{0,1}});CorboTaskResult result{{}};corbo_task_block_on(root,&result);}}else{{CorboTaskResult result{{}};corbo_task_block_on(control->task,&result);}}
release(stack,frame);corbo_runtime_close(deferred_runtime);deferred_runtime=nullptr;
auto selected=component(stack,data,Cell{{{leaf_key},{leaf_offset},{leaf_size},8}});assert(load(stack,component(stack,selected,Cell{{{number_key},{number_offset},8,8}}),K{{64,1}})==(lazy?1U:9U));
{release}release(stack,data);assert(corbo_stack_info(stack).live_slots==0);corbo_stack_close(stack);}}
"#,
        cpp = info.emit_cpp(),
        count = f.requirements.len().max(1),
        data_size = data.layout.size,
        frame_size = deferred.frame.size,
        frame_align = deferred.frame.align,
        capture_key = capture.ty.index() + 1,
        capture_offset = capture.offset,
        leaf_key = leaf.ty.index() + 1,
        leaf_offset = leaf.offset,
        leaf_size = leaf_layout.layout.size,
        number_key = number.ty.index() + 1,
        number_offset = number.offset
    );
    for output in native_runs(&source, &["normal", "cancel", "lazy"]) {
        assert!(output.status.success(), "{output:?}");
    }
    let output = run_program(p, false);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn async_selected_receiver_preserves_its_saved_input_and_replacement_binding() {
    let prefix = "struct Leaf{n:i64;new(n:i64){self.n=n;}}struct Part{leaf:Leaf;new(){self.leaf=Leaf::new(1);}async fn replace(self){self.leaf=Leaf::new(9);yield;}}struct Data{a:Part;b:Part;new(){self.a=Part::new();self.b=Part::new();}fn index(self,i:usize)Part from self.a|self.b{if i==0{return self.a;}return self.b;}}";
    for (index, expected) in [(0, 91), (1, 19)] {
        let code = format!(
            "{prefix}async fn parent()i64{{let data=Data::new();{{let selected=data[{index}];selected.replace().await;}}return data.a.leaf.n*10+data.b.leaf.n;}}fn main(){{let future=parent();}}"
        );
        drive_source_body(
            &code,
            "parent",
            &format!("assert(load(stack,output,K{{64,1}})=={expected});"),
        );
    }
}

#[test]
fn unstarted_future_enum_capture_finalization_uses_the_future_root_guards() {
    for variant in ["First", "Second"] {
        let source = "struct Item{
            counter:i64;
            new(counter:i64){self.counter=counter;}
            fn clean(self){self.counter+=1;mark(self.counter);}
        }
        enum Choice{First(Item),Second(Item)}
        async fn work(value:retain Choice){yield;}
        fn main()i64{let counter=0;{let future=work(Choice::VARIANT(Item::new(counter)));}return counter;}"
            .replace("VARIANT", variant);
        assert_trace(&source, 0, &[1]);
    }
}

#[test]
fn consuming_join_preserves_result_storage_and_restitutes_inputs_without_suspending_main() {
    assert_babi(
        "struct Data{n:i64;new(){self.n=0;}}
         async fn update(data:Data){yield;data.n=42;}
         async fn read(data:Data)Data from data{yield;return data;}
         #(type:F)#(type:R)fn finish(handle:retain F) R {return handle.join();}
         async fn application()i64{
             let data=Data::new();
             update(data).await;
             {let active=read(data).await;if active.n!=42{return 1;}}
             let n=data.n;return n;
         }
         fn main()i64{let task=babi::spawn(application());return finish(task);}",
        42,
        &[],
    );
}

#[test]
fn forwarding_await_through_a_local_preserves_the_original_input() {
    assert_babi(
        "struct Item { n:i64; new(){self.n=41;} }
         async fn acquire(a:Item) Item from a {yield;return a;}
         fn inspect(x:read Item){}
         #(type:F)
         async fn forward(job:retain F) Item {
             let x:Item=job.await;
             inspect(x);
             return x;
         }
         async fn test()i64{
             let item=Item::new();
             {let value=forward(acquire(item)).await;value.n+=1;}
             let n=item.n;
             return n;
         }
         fn main()i64{let task=babi::spawn(test());return task.join();}",
        42,
        &[],
    );
}

#[test]
fn ordinary_join_methods_and_effectful_wait_wrappers_keep_their_own_bodies() {
    assert_babi(
        "struct Job{new(){} fn join(self:retain)i64{return 40;}}
         async fn task()i64{yield;return 2;}
         #(type:F)fn finish(future:retain F)i64{let n=future.join();return n+1;}
         fn main()i64{let job=Job::new();let handle=babi::spawn(task());return job.join()+finish(handle);}",
        43,
        &[],
    );
}

#[test]
fn anonymous_futures_share_named_waits_and_capture_storage() {
    assert_babi(
        "async fn one()i64{yield;return 1;}
         #(type:F)fn finish(job:retain send F)i64{return job.join();}
         fn main()i64{
             let n=41;
             let handle=babi::spawn({let x=one().await;yield;return n+x;});
             return finish(handle);
         }",
        42,
        &[],
    );
}

#[test]
fn propagated_payload_survives_nested_future_and_call_scope_exit() {
    assert_babi(
        r#"
        #(type:T) #(type:E) enum Result { Ok(T), #(?) Err(E) }
        enum Fault { Os(i64), Closed }

        async fn nested(flag:bool) Result<usize,Fault> {
            yield;
            if flag { return Result::Err(Fault::Os(40)); }
            return Result::Ok(2);
        }

        async fn value(flag:bool) Result<usize,Fault> {
            return nested(flag).await;
        }

        async fn process(flag:bool) Result<i64,Fault> {
            {
                let future = value(flag);
                let n = future.await?;
                if n != 2 { return Result::Ok(0); }
            }
            return Result::Ok(2);
        }

        async fn application() i64 {
            let n = process(false).await?.return(1);
            match process(true).await {
                Result::Err(e) => {
                    match e { Fault::Os(code) => {return n+code;}, _ => {return 1;} }
                },
                _ => {return 1;}
            }
        }
        fn main() i64 {let task=babi::spawn(application());return task.join();}"#,
        42,
        &[],
    );
}

#[test]
fn await_and_join_select_the_completed_return_path_before_releasing_the_frame() {
    for (flag, expected) in [("true", &[1, 2, 3][..]), ("false", &[2, 3][..])] {
        let source = "
            struct Item{
                n:i64;
                new(n:i64){self.n=n;}
                fn clean(self){mark(self.n);}
            }
            async fn choose(flag:bool, previous:Item) Item from previous{
                yield;
                if flag{return Item::new(1);}
                return previous;
            }
            async fn test()i64{
                let original=Item::new(3);
                {let result=choose(FLAG,original).await;}
                mark(2);
                return 42;
            }
            fn main()i64{let task=babi::spawn(test());return task.join();}"
            .replace("FLAG", flag);
        assert_babi(&source, 42, expected);
    }
}
