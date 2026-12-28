use super::*;

#[test]
fn constructors_select_by_arity_and_types_independently_of_order() {
    returns(
        r#"
        struct Item {
            x: i64;
            new(value: bool) {
                if value { self.x = 10; } else { self.x = 5; }
            }
            new() { self.x = 4; }
            new(value: i64) { self.x = value; }
            new(a: i64, b: i64) { self.x = a + b; }
        }

        fn number() i64 { return 20; }

        fn main() i64 {
            let a = Item::new();
            let b = Item::new(number());
            let c = Item::new(true);
            let d = Item::new(4, 4);
            return a.x + b.x + c.x + d.x;
        }
        "#,
        42,
    );
}

#[test]
fn storage_aliases_select_the_item_constructor_and_clean_every_slot_once() {
    let source = format!(
        "{}\n{}",
        include_str!("../../stdlib/src/collections.crb"),
        r#"
        struct Item {
            x: i64;
            new() { self.x = 20; }
            new(n: i64) { self.x = n; }
            new(b: bool) { self.x = 3; }
            fn clean(self) { mark(self.x); }
        }

        fn number() i64 { return 9; }

        #(datastack:region_size=1K)
        fn main() i64 {
            let items = Vector<Item>::new();
            items.push();
            items.push(true);
            items.push(number());
            let n = 10;
            items.new(n);
            return items.index(0).x + items.index(1).x
                + items.index(2).x + items.index(3).x;
        }
        "#
    );
    assert_trace(&source, 42, &[10, 9, 3, 20]);
}

#[test]
fn constructor_overloads_inside_generic_bodies_use_concrete_arguments() {
    returns(
        r#"
        struct Item {
            x: i64;
            new(n: i64) { self.x = n; }
            new(b: bool) { self.x = 2; }
        }
        #(type:T)
        fn make(t: T) i64 {
            let item = Item::new(t);
            return item.x + 0;
        }
        #(type:T)
        fn create() T { return T::new(number()); }
        fn number() i64 { return 20; }

        fn main() i64 {
            let item = create<Item>();
            return item.x + make<i64>(20) + make<bool>(true);
        }
        "#,
        42,
    );
}

#[test]
fn generic_owners_support_explicit_and_inferred_constructor_arguments() {
    returns(
        r#"
        #(type:T)
        struct Box {
            x: T;
            new(a: T) { self.x = a; }
            new(a: T, b: bool) { self.x = a; }
        }
        fn main() i64 {
            let x = Box<i64>::new(20);
            let y = Box::new(22, true);
            return x.x + y.x;
        }
        "#,
        42,
    );
}

#[test]
fn explicit_width_selects_between_two_integer_constructors() {
    returns(
        r#"
        struct Item {
            x: i64;
            new(n: u8) { self.x = 0; }
            new(n: i64) { self.x = n; }
        }
        fn main() i64 {
            let n: i64 = 42;
            let a = Item::new(n);
            return a.x + 0;
        }
        "#,
        42,
    );
}
