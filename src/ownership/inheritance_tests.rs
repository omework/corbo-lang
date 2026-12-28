use super::*;

const TOKEN: &str = r#"
struct Token {
    n: i64;
    new() { self.n = 40; }
    new(source: read Token) inherits source { self.n = source.n; }
    fn duplicate(self: read) Token inherits self {
        return Token::new(self);
    }
}
fn consume(t: retain Token) {}
"#;

fn validate(body: &str) -> Result<(), Vec<OwnershipError>> {
    let mut p = typed(&format!("{TOKEN} {body}"));
    OwnershipAnalyzer::new().resolve(&mut p)
}

#[test]
fn inherits_delegates_to_constructor_without_masking_the_descriptor() {
    validate(
        "fn main(){let a=Token::new(); let b=a.duplicate(); let c=b.duplicate();
        a.n=3; b.n=4; c.n=5; consume(a); consume(c); consume(b);}",
    )
    .unwrap();
}

#[test]
fn inherits_last_member_controls_restitution() {
    let prefix = "fn main(){let original=Token::new(); {let a:=original;
        let b=a.duplicate(); let c=b.duplicate(); consume(b); a.n=41; c.n=1;";
    validate(&format!("{prefix} }} original.n=42; }}")).unwrap();
    assert!(validate(&format!("{prefix} original.n=3; }} }}")).is_err());
}

#[test]
fn inherits_rejects_missing_wrong_and_unadvertised_sources() {
    for case in [
        "fn wrong(a:read Token,b:read Token)Token inherits a{return b.duplicate();}",
        "fn missing(a:read Token)Token inherits a{return Token::new();}",
        "fn hidden(a:read Token)Token{return a.duplicate();}",
        "fn alias(a:Token)Token inherits a{return a;}",
    ] {
        let errors = validate(case).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| matches!(e.error, ValidationError::ReturnRelationship { .. })),
            "{case}: {errors:?}"
        );
    }
}

const HOLDERS: &str = r#"
struct Holder:scope {
    p:Address<i64>;
    new(n:i64) #(return:n) {unchecked{self.p=addrof(n);}}
}
struct Ticket:scope {
    new(source:read Holder) inherits source {}
    new(source:read Ticket) inherits source {}
}
fn retire(h:retain Holder){}
fn close(t:retain Ticket){}
"#;

#[test]
fn inherits_original_ends_before_both_peers() {
    let source = format!(
        "{HOLDERS} fn main(){{let n=1;let a=Holder::new(n);
        let b=Ticket::new(a);let c=Ticket::new(b);retire(a);"
    );
    validate(&format!("{source} close(b);close(c);n=4;}}")).unwrap();
    for early in ["n=4;", "close(b);n=4;", "close(c);n=4;"] {
        let errors = validate(&format!("{source} {early} }}")).unwrap_err();
        assert!(
            errors.iter().any(|e| matches!(
                e.error,
                ValidationError::Inactive(_)
                    | ValidationError::Unavailable(_)
                    | ValidationError::DestinationState { .. }
            )),
            "{errors:?}"
        );
    }
}

#[test]
fn inherits_scope_limit_and_retained_argument_are_checked() {
    let source = format!(
        "{HOLDERS} fn leak(n:i64)scope Ticket {{let h=Holder::new(n);return Ticket::new(h);}}"
    );
    assert!(validate(&source).is_err());
    let mut invalid = Program::new(parsed("struct T{new(x:retain i64)inherits x{}}"));
    crate::resolver::Resolver::new()
        .resolve(&mut invalid)
        .unwrap();
    assert!(
        crate::type_analysis::TypeAnalyzer::new()
            .resolve(&mut invalid)
            .is_err()
    );
    let mut unknown = Program::new(parsed("fn bad(x:i64)i64 inherits missing{return 1;}"));
    assert!(
        crate::resolver::Resolver::new()
            .resolve(&mut unknown)
            .is_err()
    );
}

#[test]
fn inherits_guarded_move_and_last_member_on_each_exit() {
    let source = format!(
        "{HOLDERS} fn f(flag:read bool){{let n=1;let a=Holder::new(n);
        let b=Ticket::new(a);let moved=b;retire(a);"
    );
    validate(&format!(
        "{source} if flag {{close(moved);n=4;return;}} close(moved);n=5;}}"
    ))
    .unwrap();
    assert!(validate(&format!("{source} if flag {{close(moved);}} n=5;}}")).is_err());
}

#[test]
fn inherits_call_only_read_ends_but_existing_read_persists() {
    validate("fn main(){let a=Token::new();let b=a.duplicate();b.n=4;}").unwrap();
    let errors = validate("fn main(){let a=Token::new();with(read a){let b=a.duplicate();b.n=4;}}")
        .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| matches!(e.error, ValidationError::ReadOnly(_))),
        "{errors:?}"
    );
}

#[test]
fn inherits_formal_position_is_resolved_and_published() {
    let mut p = typed(&format!(
        "{TOKEN} fn relay(x:i64,other:read Token)Token inherits other{{return other.duplicate();}}"
    ));
    OwnershipAnalyzer::new().resolve(&mut p).unwrap();
    let signature = p
        .ownership()
        .unwrap()
        .bodies()
        .find(|b| b.effects.parameters.len() == 2)
        .unwrap();
    let contract = signature.effects.return_contract.as_ref().unwrap();
    assert_eq!(contract.inherits, Some(1));
    assert!(contract.alternatives.is_empty());
}

#[test]
fn inherits_delegating_scoped_result_observes_last_release() {
    let source = format!(
        "{HOLDERS}
        fn make(h:read Holder)scope Ticket inherits h{{return Ticket::new(h);}}
        fn f(){{let n=1;let a=Holder::new(n); let b=make(a); retire(a);"
    );
    validate(&format!("{source} close(b);n=4;}}")).unwrap();
    assert!(validate(&format!("{source} n=4;}}")).is_err());
}

#[test]
fn inherits_loop_does_not_accumulate_ended_members() {
    validate(&format!(
        "{HOLDERS} fn f(){{let n=1;let a=Holder::new(n);let i=0;
        while i<3 {{let b=Ticket::new(a);i+=1;}} retire(a);n=42;}}"
    ))
    .unwrap();
}
