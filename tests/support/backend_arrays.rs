use super::*;

#[test]
fn layout_and_constant_length_are_inline_and_distinct_from_regions() {
    let program = ready(
        r#"
        const HALF:usize = 2 * u32::SIZE;
        const COUNT:usize = HALF + HALF;
        struct Packet {
            bytes:[u8; COUNT];
            tag:u32;
            new(){self.bytes=[0; COUNT];self.tag=1;}
        }
        fn main() i64 {
            let packet=Packet::new();
            packet.bytes[15]=42;
            if Packet::SIZE!=20 {return 1;}
            if [u8;16]::SIZE!=16 {return 2;}
            if [u32;0]::ALIGN!=4 {return 3;}
            if packet.bytes.len()!=16 {return 4;}
            if packet.bytes.capacity()!=16 {return 5;}
            if packet.bytes[15]==42 {return 42;}
            return 0;
        }
    "#,
    );
    let layouts = &program.memory().unwrap().layouts;
    let array=layouts.iter().find(|(ty,_)|matches!(program.types().get(*ty),Some(types::Type::Array(item,16)) if matches!(program.types().get(*item),Some(types::Type::Builtin(ast::BuiltinTypeKind::U8))))).unwrap().1;
    assert_eq!(array.layout.size, 16);
    assert_eq!(array.fields.len(), 16);
    for (index, field) in array.fields.values().enumerate() {
        assert_eq!(field.offset, index as u64);
        assert!(field.inline_layout.is_some());
    }
    let output = run_program(program, false);
    assert_eq!(output.status.code(), Some(42), "{output:?}");
}

#[test]
fn each_repetition_constructs_and_cleans_one_distinct_item_in_order() {
    let p = traced_program(
        r#"
        struct Item {
            n:i64;
            new(counter:i64){ counter+=1;self.n=counter;mark(counter); }
            fn clean(self){mark(self.n+32);}
        }
        fn main()i64{
            let c=64;
            let empty=[Item::new(c);0];
            let items=[Item::new(c);3];
            items[1].n+=2;
            if c!=67 {return 1;}
            if items[0].n!=65 {return 2;}
            if items[1].n!=68 {return 3;}
            if items[2].n!=67 {return 4;}
            return 42;
        }
    "#,
    );
    let output = run_program(p, true);
    assert_eq!(output.status.code(), Some(42), "{output:?}");
    assert_eq!(output.stdout.get(..3), Some(&b"ABC"[..]));
    let mut cleaned = output.stdout[3..].to_vec();
    cleaned.sort();
    assert_eq!(cleaned, b"acd");
}

#[test]
fn nested_lists_and_dynamic_subscripts_reuse_the_saved_cell() {
    returns(
        r#"fn main()i64{
        let rows=[[1,2],[3,4]];
        let i:usize=1;
        rows[i][0]=40;
        return rows[1][0]+rows[0][1];
    }"#,
        42,
    );
}

#[test]
fn inferred_list_and_returned_array_preserve_disjoint_restitution() {
    returns(
        r#"fn make()[i64;3]{return [10,20,12];}
        fn main()i64{
            let a=make();
            {let x:=a[0];let y:=a[1];x+=y;}
            let i:usize=0;
            let sum=0;
            while i<a.len(){sum+=a[i];i+=1;}
            return sum-20;
        }"#,
        42,
    );
}

#[test]
fn generic_array_parameter_and_partial_return_use_the_element_type() {
    returns(
        r#"#(type:T)
        fn first(a:[T;2])T leaves a - [0]{return a[0];}
        fn main()i64{let a=[42,2];if a.len()!=2{return 1;}let x=first(a);return x+0;}"#,
        42,
    );
}

#[test]
fn unique_partial_return_keys_allow_disjoint_acquisitions() {
    returns(
        r#"fn get(a:[i64;3],i:usize)i64
        leaves a - [i]{return a[i];}
        fn main()i64{let a=[10,20,12];{let x:=get(a,0);let y:=get(a,1);x+=y;}return a[0]+a[2];}"#,
        42,
    );
}

#[test]
fn dynamic_out_of_bounds_fails_before_access() {
    let output = run("fn main()i64{let a=[1,2];let i:usize=2;return a[i]+1;}");
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("array index out of bounds"),
        "{output:?}"
    );
}

#[test]
fn failed_repeat_cleans_exactly_the_completed_prefix_and_restitutes_the_input() {
    assert_trace(
        r#"
        enum Outcome<T> { Ok(T), #(?) Err(i64) }
        struct Item {
            id: i64;
            new(value: i64) { self.id = value; }
            fn clean(self) { mark(88); }
        }
        fn next(counter: i64) Outcome<Item> {
            counter += 1;
            if counter == 3 { return Outcome::Err(9); }
            return Outcome::Ok(Item::new(counter));
        }
        fn attempt(counter: i64) Outcome<()> {
            let items = [next(counter)?; 4];
            return Outcome::Ok(());
        }
        fn main() i64 {
            let counter = 0;
            if let ok = attempt(counter) { return 1; }
            return counter + 39;
        }
    "#,
        42,
        b"XX",
    );
}

#[test]
fn scalar_repetition_copies_each_value_and_empty_lists_use_the_declared_type() {
    returns(
        r#"fn main() i64 {
        let empty: [u8; 0] = [];
        if empty.len() != 0 { return 1; }
        let source = 20;
        let a = [source; 2];
        a[1] += 2;
        if source != 20 { return 2; }
        return a[0] + a[1];
    }"#,
        42,
    );
}

#[test]
fn fixed_array_of_aggregates_survives_return_and_nested_restitution() {
    returns(
        r#"
        struct Item { n:i64; new(n:i64){ self.n=n; } }
        fn make()[Item;2]{return [Item::new(1),Item::new(20)];}
        fn main()i64{
            let items=make();
            let index:usize=1;
            { let cell:=items[index]; cell.n+=21; }
            return items[0].n + items[1].n;
        }"#,
        42,
    );
}
