use super::*;

#[test]
fn sparse_metadata_updates_skip_raw_cells_inside_variant_guards() {
    let p = ready(concat!(
        "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){self.data.push(7);}}",
        "enum Wrapped{Present(Bytes),Absent}",
        "fn main()i64{let value=Wrapped::Present(Bytes::new());",
        "match value{Wrapped::Present(bytes)=>{if bytes.data[0]==7{return 42;}},_=>{}}return 1;}"
    ));
    assert_eq!(run_program(p, false).status.code(), Some(42));
}

#[test]
fn sequence_cleanup_callbacks_receive_the_saved_region_capacity() {
    let p = ready(concat!(
        "#(datastack:region_size=4K)struct Blob{data:[u8];new(){}}",
        "struct Item{counter:i64;blob:Blob;new(counter:i64){self.counter=counter;self.blob=Blob::new();}fn clean(self){self.blob=Blob::new();self.counter+=1;}}",
        "struct List{items:[Item];new(){}}",
        "fn consume(list:retain List){}fn forward(list:retain List){consume(list);}",
        "fn main()i64{let list=List::new();forward(list);return 3;}"
    ));
    let output = run_program(p.clone(), false);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let named = |name| {
        p.type_of_symbol(p.symbols().lookup(p.root_scope(), name).unwrap())
            .unwrap()
    };
    let item = named("Item");
    let blob = named("Blob");
    let list = named("List");
    let memory = p.memory().unwrap();
    let item_layout = memory.layouts.get(item).unwrap();
    let blob_layout = memory.layouts.get(blob).unwrap();
    let list_layout = memory.layouts.get(list).unwrap();
    let stored = memory
        .bodies()
        .flat_map(|b| &b.regions)
        .find(|r| r.element == item)
        .unwrap()
        .element_cell;
    let counter = item_layout.fields.values().find(|f| f.ty != blob).unwrap();
    let member = item_layout.fields.values().find(|f| f.ty == blob).unwrap();
    let bytes = blob_layout.fields.values().next().unwrap();
    let items = list_layout.fields.values().next().unwrap();
    let declaration = p
        .symbols()
        .symbol(p.symbols().lookup(p.root_scope(), "forward").unwrap())
        .unwrap()
        .declaration;
    let (function, forward) = p
        .backend()
        .unwrap()
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.key.declaration == declaration)
        .unwrap();
    assert!(forward.requirements.is_empty());
    let source = format!(
        r#"
#include <corbo/runtime.h>
#include <cassert>
static unsigned inherited_allocations=0;
static CorboAddress observe_reserve(CorboStack* s,uint64_t size,uint64_t alignment,uint64_t tail) noexcept {{
 if(size==8192 && tail==1)++inherited_allocations;
 return corbo_stack_reserve(s,size,alignment,tail);
}}
#define corbo_stack_reserve observe_reserve
#define CORBO_NO_MAIN
{cpp}
#undef corbo_stack_reserve
int main() noexcept {{
 using namespace corbo_generated;
 auto* stack=corbo_stack_open(1024*1024);
 Ref root,elements,original_bytes;reserve(stack,root,{list_size},8,0);reserve(stack,elements,{stride},8,0);reserve(stack,original_bytes,4096,1,1);
 Cell element{{{item_key},0,{item_size},8}},counter{{{counter_key},{counter_offset},8,8}},blob{{{blob_key},{blob_offset},{blob_size},8}},bytes{{{bytes_key},{bytes_offset},16,8}},items{{{items_key},{items_offset},16,8}};
 clear_cell(stack,elements,element);auto value=component(stack,elements,element);
 clear_cell(stack,value,counter);auto count=component(stack,value,counter);store(stack,count,K{{64,0}},0);
 clear_cell(stack,value,blob);auto data=component(stack,value,blob);clear_cell(stack,data,bytes);
 bind_backing(stack,component(stack,data,bytes),view(stack,original_bytes,0,0,1),0);
 clear_cell(stack,root,items);bind_backing(stack,component(stack,root,items),elements,1);
 auto live=corbo_stack_info(stack).live_slots;
 (void)f{function}(stack,Ref{{}},root,argument_payload(root),8192);
 assert(load(stack,count,K{{64,0}})==1);assert(inherited_allocations==1);
 assert(corbo_stack_info(stack).live_slots==live);
 release(stack,original_bytes);release(stack,elements);release(stack,root);corbo_stack_reclaim(stack);corbo_stack_close(stack);
}}
"#,
        cpp = p.backend().unwrap().emit_cpp(),
        list_size = list_layout.layout.size,
        stride = stored.size,
        item_key = item_layout.ty.index() + 1,
        item_size = item_layout.layout.size,
        counter_key = counter.ty.index() + 1,
        counter_offset = counter.offset,
        blob_key = member.ty.index() + 1,
        blob_offset = member.offset,
        blob_size = blob_layout.layout.size,
        bytes_key = bytes.ty.index() + 1,
        bytes_offset = bytes.offset,
        items_key = items.ty.index() + 1,
        items_offset = items.offset,
    );
    for output in native_runs(&source, &["normal"]) {
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn returned_wrapper_preserves_path_dependent_component_restitution() {
    // A variant can carry a temporary input or an owned item. A struct
    // field would require the item to be definitive on both paths.
    for (flag, expected) in [("1==1", &[11, 20, 21][..]), ("1==0", &[20, 21][..])] {
        let source = "
            struct Item{
                counter:i64;
                new(counter:i64){self.counter=counter;}
                fn clean(self){self.counter+=1;mark(self.counter);}
            }
            enum Wrap{Value(Item)}
            fn choose(flag:bool,old:Item,count:i64)Item from old{
                if flag{return Item::new(count);}return old;
            }
            fn prepare(flag:bool,old:Item,count:i64)Wrap from old{
                let selected=choose(flag,old,count);
                return Wrap::Value(selected);
            }
            fn main()i64{
                let old=Item::new(20);
                {let wrapped=prepare(FLAG,old,10);}
                mark(old.counter);
                return 42;
            }"
        .replace("FLAG", flag);
        let program = traced_program(&source);
        let ir = program.backend().unwrap();
        let cpp = ir.emit_cpp();
        assert!(cpp.contains("return_pc="));
        assert!(!cpp.contains("same_binding(v[") && !cpp.contains("same_binding(component("));
        assert!(
            ir.functions
                .iter()
                .flat_map(|f| &f.blocks)
                .all(|block| !matches!(
                    block.terminator,
                    backend::Terminator::SelectBinding { .. }
                ))
        );
        let result = run_program(program, true);
        assert_eq!(result.status.code(), Some(42));
        assert_eq!(result.stdout, expected);
    }
}
#[test]
fn stored_general_and_recursive_sequence_descriptors_execute_shared_finalizers() {
    let output = run(
        "#(datastack:region_size=4K)struct Data{items:[i64];new(){}}fn main()i64{let data=Data::new();{let loan:=data;}return 3;}",
    );
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert_trace(
        "#(datastack:region_size=4K)
        struct Node{
            counter:i64;
            children:[Node];
            new(counter:i64){self.counter=counter;}
            fn clean(self){self.counter+=1;mark(self.counter);}
        }
        fn main()i64{let count=0;{let node=Node::new(count);}return count;}",
        0,
        &[1],
    );
}

#[test]
fn nonempty_sequence_callbacks_preserve_temporarily_acquired_elements_and_cross_workspace_fields() {
    let p = ready(
        "#(datastack:region_size=4K)struct Item{counter:i64;new(counter:i64){self.counter=counter;}fn clean(self){self.counter+=1;}}struct Data{items:[Item];new(){}}fn consume(data:retain Data){}fn inspect(data:Data){let item:=data.items[1];}fn main(){let data=Data::new();if data.items.len()>1{inspect(data);}consume(data);}",
    );
    let item = p
        .type_of_symbol(p.symbols().lookup(p.root_scope(), "Item").unwrap())
        .unwrap();
    let data = p
        .type_of_symbol(p.symbols().lookup(p.root_scope(), "Data").unwrap())
        .unwrap();
    let item_layout = p.memory().unwrap().layouts.get(item).unwrap();
    let data_layout = p.memory().unwrap().layouts.get(data).unwrap();
    let cell = p
        .memory()
        .unwrap()
        .bodies()
        .flat_map(|b| &b.regions)
        .find(|r| r.element == item)
        .unwrap()
        .element_cell;
    let counter = item_layout.fields.values().next().unwrap();
    let items = data_layout.fields.values().next().unwrap();
    let decl = p
        .symbols()
        .symbol(p.symbols().lookup(p.root_scope(), "consume").unwrap())
        .unwrap()
        .declaration;
    let module = p.backend().unwrap();
    let (function, consume) = module
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.key.declaration == decl)
        .unwrap();
    let inspect = p
        .symbols()
        .symbol(p.symbols().lookup(p.root_scope(), "inspect").unwrap())
        .unwrap()
        .declaration;
    let inspector = module
        .functions
        .iter()
        .position(|f| f.key.declaration == inspect)
        .unwrap();
    assert!(consume.requirements.is_empty());
    let cpp = module.emit_cpp();
    let source = format!(
        r#"
#define CORBO_NO_MAIN
{cpp}
#include <cassert>
int main() noexcept {{
 using namespace corbo_generated;
 auto* stack=corbo_stack_open(1024*1024);auto* other=corbo_stack_open(1024*1024);
 Ref root,data,counters,remote_item;reserve(stack,root,{root_size},8,0);reserve(stack,data,{data_size},8,{stride});reserve(other,counters,16,8,0);reserve(other,remote_item,{item_size},8,0);
 auto first=view(other,counters,0,8,8),second=view(other,counters,8,8,8);store(other,first,K{{64,0}},0);store(other,second,K{{64,0}},0);
 Cell element{{{item_key},0,{item_size},8}},counter{{{counter_key},{counter_offset},8,8}},items{{{items_key},{items_offset},16,8}};
 auto one=view(stack,data,0,{stride},8),two=view(stack,data,{stride},{stride},8);clear_cell(stack,one,element);clear_cell(stack,two,element);
 auto owned=component(stack,one,element);clear_cell(stack,owned,counter);clear_cell(other,remote_item,counter);
 bind_cell(stack,owned,counter,first);bind_cell(other,remote_item,counter,second);
 bind_cell(stack,two,element,remote_item);
 clear_cell(stack,root,items);auto descriptor=component(stack,root,items);bind_backing(stack,descriptor,data,2);
 // Execute the actual compiled acquisition and restitution before consuming both elements.
 (void)f{inspector}(stack,Ref{{}},root,argument_payload(root));
 assert(load(other,second,K{{64,0}})==0);
 assert(same_binding(component(stack,two,element),remote_item));
 (void)f{function}(stack,Ref{{}},root,argument_payload(root));
 assert(load(other,first,K{{64,0}})==1);assert(load(other,second,K{{64,0}})==1);
 release(other,remote_item);release(other,counters);release(stack,data);release(stack,root);
 corbo_stack_reclaim(other);corbo_stack_close(other);corbo_stack_reclaim(stack);corbo_stack_close(stack);
}}
"#,
        root_size = data_layout.layout.size,
        data_size = cell.size * 2,
        stride = cell.size,
        item_size = item_layout.layout.size,
        item_key = item_layout.ty.index() + 1,
        counter_key = counter.ty.index() + 1,
        counter_offset = counter.offset,
        items_key = items.ty.index() + 1,
        items_offset = items.offset,
    );
    for output in native_runs(&source, &["normal"]) {
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn recursive_sequence_callbacks_visit_each_owned_descendant_once() {
    let p = ready(
        "#(datastack:region_size=4K)struct Node{counter:i64;children:[Node];new(counter:i64){self.counter=counter;}fn clean(self){self.counter+=1;}}fn consume(node:retain Node){}fn main(){let count=0;let root=Node::new(count);consume(root);}",
    );
    let node = p
        .type_of_symbol(p.symbols().lookup(p.root_scope(), "Node").unwrap())
        .unwrap();
    let layout = p.memory().unwrap().layouts.get(node).unwrap();
    let counter = layout
        .fields
        .values()
        .find(|f| !matches!(p.types().get(f.ty), Some(types::Type::Sequence(_))))
        .unwrap();
    let children = layout.fields.values().find(|f| f.ty != counter.ty).unwrap();
    let cell = p
        .memory()
        .unwrap()
        .bodies()
        .flat_map(|b| &b.regions)
        .find(|r| r.element == node)
        .unwrap()
        .element_cell;
    let decl = p
        .symbols()
        .symbol(p.symbols().lookup(p.root_scope(), "consume").unwrap())
        .unwrap()
        .declaration;
    let module = p.backend().unwrap();
    let (function, consume) = module
        .functions
        .iter()
        .enumerate()
        .find(|(_, f)| f.key.declaration == decl)
        .unwrap();
    assert!(consume.requirements.is_empty());
    let cpp = module.emit_cpp();
    let source = format!(
        r#"
#define CORBO_NO_MAIN
{cpp}
#include <cassert>
int main() noexcept {{
 using namespace corbo_generated;
 auto* stack=corbo_stack_open(1024*1024);auto* other=corbo_stack_open(1024*1024);
 Ref root,first_level,second_level,counters;reserve(stack,root,{size},8,0);reserve(stack,first_level,2*{stride},8,0);reserve(stack,second_level,{stride},8,0);reserve(other,counters,32,8,0);
 Cell node{{{item_key},0,{size},8}},counter{{{counter_key},{counter_offset},8,8}},children{{{children_key},{children_offset},16,8}};
 auto a=view(stack,first_level,0,{stride},8),b=view(stack,first_level,{stride},{stride},8),c=view(stack,second_level,0,{stride},8);
 clear_cell(stack,a,node);clear_cell(stack,b,node);clear_cell(stack,c,node);
 Ref nodes[]={{root,component(stack,a,node),component(stack,b,node),component(stack,c,node)}};
 for(unsigned i=0;i<4;++i){{
   auto count=view(other,counters,i*8,8,8);store(other,count,K{{64,0}},0);
   clear_cell(stack,nodes[i],counter);bind_cell(stack,nodes[i],counter,count);
   clear_cell(stack,nodes[i],children);auto descriptor=component(stack,nodes[i],children);
   store(stack,view(stack,descriptor,0,8,8),K{{64,0}},0);store(stack,view(stack,descriptor,8,8,8),K{{64,0}},0);
 }}
 bind_backing(stack,component(stack,nodes[0],children),first_level,2);
 bind_backing(stack,component(stack,nodes[1],children),second_level,1);
 (void)f{function}(stack,Ref{{}},root,argument_payload(root));
 for(unsigned i=0;i<4;++i)assert(load(other,view(other,counters,i*8,8,8),K{{64,0}})==1);
 release(stack,second_level);release(stack,first_level);release(stack,root);release(other,counters);
 corbo_stack_reclaim(other);corbo_stack_close(other);corbo_stack_reclaim(stack);corbo_stack_close(stack);
}}
"#,
        size = layout.layout.size,
        stride = cell.size,
        item_key = layout.ty.index() + 1,
        counter_key = counter.ty.index() + 1,
        counter_offset = counter.offset,
        children_key = children.ty.index() + 1,
        children_offset = children.offset
    );
    for output in native_runs(&source, &["normal"]) {
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn finite_byte_push_and_saved_index_selection_execute_through_the_pipeline() {
    returns(
        "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn main()i64{let bytes=Bytes::new();bytes.data.push(7);bytes.data.push(9);let index:usize=0;{let first:=bytes.data[index];index=1;first=3;}if bytes.data[0]!=3{return 1;}if bytes.data[1]!=9{return 2;}let a=bytes.data[0];let b=bytes.data[0];if a!=b{return 3;}return 42;}",
        42,
    );
}

#[test]
fn finite_scalar_cells_and_disjoint_byte_regions_execute_without_relocation() {
    returns(
        "#(datastack:region_size=1K)struct Values{data:[i64];new(){}}fn append(data:[i64],item:retain i64){data.push(item);}fn main()i64{let values=Values::new();append(values.data,10);append(values.data,20);{let a:=values.data[0];let b:=values.data[1];a+=2;b+=3;}return values.data[0]+values.data[1];}",
        35,
    );
    returns(
        "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn main()i64{let bytes=Bytes::new();bytes.data.push(7);bytes.data.push(8);bytes.data.push(9);{let first:=bytes.data[0];let tail:=bytes.data[1..3];first=4;tail[0]=5;tail[1]=6;}if bytes.data[0]!=4{return 1;}if bytes.data[1]!=5{return 2;}if bytes.data[2]!=6{return 3;}return 42;}",
        42,
    );
}

#[test]
fn appended_composites_keep_their_payload_address_cleanup_and_restitution() {
    let common = concat!(
        "#(datastack:region_size=1K)",
        "struct Item{counter:i64;new(counter:i64){self.counter=counter;}",
        "fn clean(self){let value=self.counter;unchecked{let p=addrof(value);",
        "@c++(includes={\"stdio.h\",\"stdint.h\"}){putchar(*static_cast<int64_t*>(${p}));}}}}",
        "struct Store{items:[Item];new(){}}",
    );
    for scenario in [
        concat!(
            "fn address(item:read Item)usize{let value:usize=0;unchecked{let p=addrof(item);let out=addrof(value);@c++(includes={\"stdint.h\"}){*static_cast<uint64_t*>(${out})=reinterpret_cast<uintptr_t>(${p});}}return value;}",
            "fn main()i64{let counter=63;{let store=Store::new();let item=Item::new(counter);",
            "let before=address(item);store.items.push(item);let after=address(store.items[0]);",
            "if before!=after{return 9;}{let acquired:=store.items[0];acquired.counter+=2;}",
            "if store.items[0].counter!=65{return 10;}}return counter;}"
        ),
        concat!(
            "fn pack(counter:i64)Store{let store=Store::new();store.items.push(Item::new(counter));return store;}",
            "fn main()i64{let counter=63;{let store=pack(counter);",
            "{let acquired:=store.items[0];acquired.counter+=2;}",
            "if store.items[0].counter!=65{return 10;}}return counter;}"
        ),
    ] {
        let output = run_program(ready(&format!("{common}{scenario}")), false);
        assert_eq!(output.status.code(), Some(63), "{output:?}");
        assert_eq!(
            output.stdout, b"A",
            "clean sees the restored element exactly once"
        );
    }
}

#[test]
fn sequence_growth_and_dynamic_index_bounds_fail_fatally() {
    for source in [
        "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn main(){let bytes=Bytes::new();let index:usize=0;let invalid=bytes.data[index];}",
        "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn main(){let bytes=Bytes::new();bytes.data.push(1);let index:usize=2;let invalid=bytes.data[index];}",
        "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn main(){let bytes=Bytes::new();let part:=bytes.data[0..0];let index:usize=0;let invalid=part[index];}",
    ] {
        let output = run(source);
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("sequence index out of bounds"),
            "{output:?}"
        );
    }
}

#[test]
fn sequence_queries_preserve_original_capacity_and_limit_derived_views() {
    returns(
        "#(datastack:region_size=1K)struct Values{data:[i64];new(){}}fn main()i64{let values=Values::new();if values.data.len()!=0{return 1;}if values.data.capacity()!=128{return 2;}values.data.push(7);if values.data.len()!=1{return 3;}if values.data.capacity()!=128{return 4;}return 42;}",
        42,
    );
}

#[test]
fn one_item_larger_than_the_region_fails_before_publication() {
    // The tag plus the largest variant exceeds 1 KiB even when the small
    // variant is active. No need to initialize 129 different fields.
    let fields = (0..128).map(|i| format!("v{i}:u64;")).collect::<String>();
    let source = format!(
        "#(datastack:region_size=1K)struct Payload{{{fields}}}enum Large{{Small,Big(Payload)}}struct Store{{items:[Large];new(){{}}}}fn main(){{let store=Store::new();store.items.push(Large::Small);}}"
    );
    let output = run(&source);
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("region capacity exceeded"),
        "{output:?}"
    );
}

#[test]
fn sequence_scalar_writes_finish_projections_and_preserve_enclosing_receipts() {
    returns(
        "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn change(data:[u8])u8{data[0]=1;return 2;}fn fill(data:[u8]){let i:usize=0;while i<data.len(){data[i]=3;i+=1;}}fn main()i64{let bytes=Bytes::new();bytes.data.push(0);bytes.data.push(0);bytes.data[0]=change(bytes.data);if bytes.data[0]!=2{return 1;}fill(bytes.data);if bytes.data[0]!=3 || bytes.data[1]!=3{return 2;}return 42;}",
        42,
    );
    returns(
        "#(datastack:region_size=1K)struct Bits{data:[bool];new(){}}fn main()i64{let bits=Bits::new();bits.data.push(true);bits.data[0]=true;let index:usize=0;bits.data[index]=false;if bits.data[0]{return 1;}return 42;}",
        42,
    );
}

#[test]
fn recursive_index_results_preserve_the_selected_callee_binding() {
    returns(
        "#(datastack:region_size=1K)struct Values{data:[i64];new(){}}fn choose(data:[i64],again:bool)i64 leaves data - [0]{if again{return choose(data,false);}return data[0];}fn main()i64{let values=Values::new();values.data.push(42);let copied=choose(values.data,true);return copied;}",
        42,
    );
}

#[test]
fn declared_call_result_keeps_its_supplied_storage_and_owned_backing() {
    returns(
        "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn four(a:retain u8,b:retain u8,c:retain u8,d:retain u8)Bytes{let value=Bytes::new();value.data.push(a);value.data.push(b);value.data.push(c);value.data.push(d);return value;}fn main()i64{let value=four(90,90,90,90);if value.data.len()!=4{return 1;}if value.data[3]!=90{return 2;}return 42;}",
        42,
    );
}

#[test]
fn unknown_prefix_and_local_insertion_run_each_item_cleanup_once() {
    let program = ready(concat!(
        "#(datastack:region_size=4K)struct Item{new(){}",
        "fn clean(self){unchecked{@c++(includes={\"stdio.h\"}){putchar(88);}}}}",
        "struct Store{items:[Item];new(){self.items.push(Item::new());}}",
        "fn main()i64{{let store=Store::new();",
        "store.items.push(Item::new());}return 42;}"
    ));
    let output = run_program(program, false);
    assert_eq!(output.status.code(), Some(42), "{output:?}");
    assert_eq!(output.stdout, b"XX");
}

#[test]
fn mutual_recursion_restitutes_the_callers_value() {
    returns(
        concat!(
            "fn left(value:i64){if value<42{value+=1;right(value);}}",
            "fn right(value:i64){if value<42{value+=1;left(value);}}",
            "fn main()i64{let value=37;left(value);return value;}"
        ),
        42,
    );
}

#[test]
fn inserted_items_outlive_the_helper_and_are_cleaned_by_the_caller() {
    for helper in ["append", "forward"] {
        let program = ready(&format!(
            concat!(
                "#(datastack:region_size=4K)",
                "struct Item{{new(){{}}fn clean(self){{unchecked{{@c++(includes={{\"stdio.h\"}}){{putchar(88);}}}}}}}}",
                "struct Store{{items:[Item];new(){{}}}}",
                "fn append(items:[Item]){{items.push(Item::new());}}",
                "fn forward(items:[Item]){{append(items);}}",
                "fn main()i64{{{{let store=Store::new();{0}(store.items);{0}(store.items);",
                "if store.items.len()!=2{{return 1;}}unchecked{{@c++(includes={{\"stdio.h\"}}){{putchar(65);}}}}}}return 42;}}"
            ),
            helper
        ));
        let output = run_program(program, false);
        assert_eq!(output.status.code(), Some(42), "{output:?}");
        assert_eq!(output.stdout, b"AXX", "{helper}");
    }
}

#[test]
fn unique_partial_returns_keep_disjoint_items_live_and_restitute_on_exit() {
    returns(
        concat!(
            "#(datastack:region_size=1K)struct Values{data:[i64];new(){}}",
            "fn get(data:[i64],i:usize)i64 leaves data - [i]{return data[i];}",
            "fn main()i64{let v=Values::new();v.data.push(39);v.data.push(2);",
            "{let item:=get(v.data,0);item+=1;}",
            "let a:=get(v.data,0);let b:=get(v.data,1);return a+b;}"
        ),
        42,
    );
}

#[test]
fn computed_unique_key_and_direct_index_share_the_same_selection() {
    returns(
        concat!(
            "#(datastack:region_size=1K)struct Values{data:[i64];new(){}}",
            "fn get(data:[i64],i:usize)i64 leaves data - [i%2]{return data[i%2];}",
            "fn main()i64{let v=Values::new();v.data.push(40);v.data.push(2);",
            "let a:=get(v.data,4);let b:=v.data[1];return a+b;}"
        ),
        42,
    );
}

#[test]
fn unique_method_keys_reuse_the_frozen_receiver_and_nested_sequence() {
    returns(
        concat!(
            "#(datastack:region_size=1K)struct Values{data:[i64];new(){}",
            "fn index(self,i:usize)i64 leaves self - .data[i]{return self.data[i];}}",
            "fn main()i64{let v=Values::new();v.data.push(40);v.data.push(2);",
            "let a:=v[0];let b:=v[1];return a+b;}"
        ),
        42,
    );
}

const VECTOR: &str = include_str!("../../stdlib/src/collections.crb");

#[test]
fn method_return_body_uses_normal_calls_storage_and_restitution() {
    returns(
        r#"
        #(datastack:region_size=1K)
        struct Items: storage<i64>(data) {
            data: [i64];
            new() {}
            system fn offset(self) usize: 0;
            fn first(self) i64 leaves self - .data[0]: self.data[0];
            fn add(self: read, n: i64) i64: n + 2;
        }
        fn main() i64 {
            let items = Items::new();
            items.new(39);
            {
                let item := items.first();
                item += 1;
            }
            let value = items.data[0];
            return items.add(value);
        }"#,
        42,
    );
}

#[test]
fn storage_provider_scalar_loop_preserves_sources_and_restitution() {
    returns(
        &format!(
            "{VECTOR}\n{}",
            r#"
        #(datastack:region_size=1K)
        fn main() i64 {
            let v=Vector<i64>::new();
            let n=10;
            {
                let acquired:=n;
                let i=0;
                while i<3 { v.push(acquired); i+=1; }
                acquired+=1;
            }
            v.new(12);
            if n!=11 {return 1;}
            if v.len()!=4 {return 2;}
            return v.index(0)+v.index(1)+v.index(2)+v.index(3);
        }"#
        ),
        42,
    );
}

#[test]
fn storage_provider_constructs_padded_items_and_cleans_once_in_reverse() {
    let source = format!(
        "{VECTOR}\n{}",
        r#"
        struct Item {
            tag: u8;
            x: i64;
            new(tag:u8,x:i64){self.tag=tag;self.x=x;}
            fn clean(self){mark(self.x);}
        }
        #(datastack:region_size=1K)
        fn main() i64 {
            let v=Vector<Item>::new();
            let i=20;
            while i<22 { v.push(1,i); i+=1; }
            {let first:=v.index(0);first.x+=2;}
            let last:=v.index(1);
            return last.x+21;
        }"#
    );
    let output = run_program(traced_program(&source), false);
    assert_eq!(output.status.code(), Some(42), "{output:?}");
    assert_eq!(output.stdout, [21, 22]);
}

#[test]
fn storage_provider_zero_size_and_field_selection() {
    let source = r#"
        struct Empty {new(){} fn clean(self){mark(9);}}
        struct Bag: storage<Empty>(items) {
            other:[u8];
            items:[Empty];
            new(){}
            alias add=new;
            system fn offset(self) usize {mark(8);return self.items.len();}
        }
        #(datastack:region_size=1K)
        fn main()i64{
            let b=Bag::new();
            b.add(); b.new();
            if b.other.len()!=0 {return 1;}
            if b.items.len()!=2 {return 2;}
            return 42;
        }"#;
    let output = run_program(traced_program(source), false);
    assert_eq!(output.status.code(), Some(42), "{output:?}");
    assert_eq!(output.stdout, [8, 8, 9, 9]);
}

#[test]
fn storage_provider_rejects_invalid_byte_offsets_before_construction() {
    for offset in ["1", "8", "18446744073709551615"] {
        let source = format!(
            r#"
            struct Item {{x:i64;new(){{mark(1);self.x=2;}}}}
            struct Pool:storage<Item>(data){{
                data:[Item];new(){{}}
                system fn offset(self)usize{{return {offset};}}
            }}
            #(datastack:region_size=1K)
            fn main(){{let v=Pool::new();v.new();}}"#
        );
        let output = run_program(traced_program(&source), false);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("invalid storage offset"),
            "{output:?}"
        );
    }
}

#[test]
fn storage_provider_rejects_occupied_and_exhausted_cells() {
    for (offset, reason) in [
        ("0", "invalid storage offset"),
        ("self.data.len()*8", "region capacity exceeded"),
    ] {
        let source = format!(
            r#"
            struct Store:storage<i64>(data){{
                data:[i64];new(){{}}
                system fn offset(self)usize{{return {offset};}}
            }}
            #(datastack:region_size=1K)
            fn main(){{let v=Store::new();let i=0;while i<129 {{v.new(i);i+=1;}}}}"#
        );
        let output = run(&source);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{output:?}"
        );
    }
}

#[test]
fn storage_provider_specializes_generic_calls_and_preserves_execution_order() {
    let source = format!(
        "{VECTOR}\n{}",
        r#"
        #(type:T)
        struct Slot { x:T; new(x:T){self.x=x;} }
        #(type:T)
        fn insert(v:Vector<T>,x:T){v.push(x);}
        fn argument(x:i64)i64{mark(x);return x+0;}
        struct Pair {
            x:i64;
            new(x:i64,y:i64){mark(4);self.x=x+y;}
        }
        struct Pairs:storage<Pair>(cells) {
            cells:[Pair];new(){}
            system fn offset(self)usize{mark(3);return 0;}
        }
        #(datastack:region_size=1K)
        fn main()i64{
            let pairs=Pairs::new();
            pairs.new(argument(1),argument(2));
            let scalars=Vector<i64>::new();
            insert<i64>(scalars,40);
            let slots=Vector<Slot<i64>>::new();
            slots.push(2);
            let s:=slots.index(0);
            return scalars.index(0)+s.x;
        }"#
    );
    assert_trace(&source, 42, &[1, 2, 3, 4]);
}

#[test]
fn storage_provider_preserves_an_individually_scoped_item_receipt() {
    returns(
        &format!(
            "{}\n{}\n{}",
            VECTOR,
            include_str!("../../stdlib/src/handle.crb"),
            r#"
        #(datastack:region_size=1K)
        fn main()i64{
            let n=42;
            {let v=Vector<Handle<i64>>::new();v.push(n);}
            return n;
        }"#
        ),
        42,
    );
}

#[test]
fn drop_last_returns_the_new_length_and_preserves_the_prefix() {
    returns(
        r#"
        #(datastack:region_size=1K)
        struct Bytes {
            data: [u8];
            new() {
                self.data.push(7);
                self.data.push(8);
            }
        }

        fn main() i64 {
            let bytes = Bytes::new();
            let remaining = bytes.data.drop_last();
            if remaining != 1 { return 1; }
            if bytes.data.len() != remaining { return 2; }
            if bytes.data[0] != 7 { return 3; }
            if bytes.data.drop_last() != 0 { return 4; }
            return 42;
        }"#,
        42,
    );
}

#[test]
fn repeated_provider_slots_have_independent_regions_and_cleanup() {
    let source = format!(
        "{VECTOR}\n{}",
        r#"
        #(datastack:region_size=4K)
        struct Item {
            data:[u8];
            new(n:read u8) {let value=n;self.data.push(value);}
            fn clean(self) {if self.data[0]==1 {mark(1);} else {mark(2);}}
        }
        fn main() i64 {
            let v=Vector<Item>::new();
            let n:u8=1;
            while n<3 {v.push(n);n+=1;}
            {let s:=v.index(0);if s.data[0]!=1 {return 1;}}
            {let s:=v.index(1);if s.data[0]!=2 {return 2;}}
            v.clear();
            v.push(1);
            return 42;
        }"#
    );
    let output = run_program(traced_program(&source), false);
    assert_eq!(output.status.code(), Some(42), "{output:?}");
    assert_eq!(output.stdout, [2, 1, 1]);
}

#[test]
fn narrow_reuses_disjoint_storage_and_evaluates_dynamic_bounds_once() {
    returns(
        "#(datastack:region_size=1K)
         struct Bytes {
             data: [u8];
             new() {}
         }
         fn bound(counter: usize) usize {
             let result = counter;
             counter += 1;
             return result;
         }
         fn main() i64 {
             let original = Bytes::new();
             original.data.push(1);
             original.data.push(2);
             {
                 let left := narrow(original, original.data[0..1]);
                 let right = narrow(original, original.data[1..2]);
                 left.data[0] = 40;
                 right.data[0] = 41;
             }
             let counter: usize = 0;
             {
                 let first = narrow(original, original.data[bound(counter)..bound(counter)]);
                 if first.data.len() != 1 { return 1; }
                 if first.data[0] != 40 { return 2; }
             }
             if counter != 2 { return 3; }
             if original.data[1] != 41 { return 4; }
             original.data.push(42);
             if original.data.len() != 3 { return 5; }
             return 42;
         }",
        42,
    );
}

#[test]
fn narrow_restitutes_to_the_selected_field_of_an_enclosing_input() {
    returns(
        "#(datastack:region_size=1K)
         struct Data {
             bytes: [u8];
             new() { self.bytes.push(42); }
         }
         struct Wrapper {
             data: Data;
             other: i64;
             new() { self.data = Data::new(); self.other = 7; }
         }
         fn first(w: read Wrapper) Data
         from w.data.bytes {
             return narrow(w.data, w.data.bytes[0..1]);
         }
         fn main() i64 {
             let w = Wrapper::new();
             {
                 let a := first(w);
                 if a.bytes[0] != 42 { return 1; }
             }
             if w.data.bytes[0] != 42 { return 2; }
             if w.other != 7 { return 3; }
             return 42;
         }",
        42,
    );
}

#[test]
fn successive_conditional_results_rejoin_after_their_last_cleanup() {
    let calls = (0..7)
        .map(|i| format!("{{let item=choose({},old);}}", i % 2 == 0))
        .collect::<String>();
    let program = traced_program(&format!(
        "
        struct Item{{n:i64;new(n:i64){{self.n=n;}}fn clean(self){{mark(self.n);}}}}
        fn choose(flag:bool,old:Item)Item from old{{
            if flag{{return Item::new(1);}}return old;
        }}
        fn main()i64{{let old=Item::new(2);{calls}return 42;}}"
    ));
    let ir = program.backend().unwrap();
    let blocks = ir.functions[ir.entry].blocks.len();
    assert!(
        blocks <= 1 + 2 * 7,
        "unrelated exits retained prior choices in {blocks} blocks"
    );
    let output = run_program(program, false);
    assert_eq!(output.status.code(), Some(42), "{output:?}");
    assert_eq!(output.stdout, [1, 1, 1, 1, 2]);
}
