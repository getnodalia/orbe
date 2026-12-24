use super::*;
use orbe_core::Variant;

fn run(src: &str) -> Result<Vm, ScriptError> {
    let mut vm = Vm::new(Script::parse(src)?);
    vm.run(&mut NoHost)?;
    Ok(vm)
}

fn global(src: &str, name: &str) -> Variant {
    run(src).unwrap().global(name).cloned().unwrap()
}

#[test]
fn recursion_loops_and_arithmetic() {
    let src = "fn fib(n) {\n if n < 2 { return n }\n return fib(n - 1) + fib(n - 2)\n}\n\
               let total = 0\nfor i in range(10) { total += fib(i) }\n";
    assert_eq!(global(src, "total"), Variant::Int(88));
    assert_eq!(global("let x = 7 / 2", "x"), Variant::Int(3));
    assert_eq!(global("let x = 7 / 2.0", "x"), Variant::Float(3.5));
    assert_eq!(global("let x = 2 + 3 * 4 - 1", "x"), Variant::Int(13));
    assert_eq!(global("let x = (2 + 3) * 4 % 7", "x"), Variant::Int(6));
}

#[test]
fn control_flow() {
    let src = "let n = 0\nlet i = 0\nwhile true {\n i += 1\n if i > 10 { break }\n \
               if i % 2 == 0 { continue }\n n += i\n}\n";
    assert_eq!(global(src, "n"), Variant::Int(25));
    let src = "let r = \"\"\nif 1 > 2 { r = \"a\" } else if 2 > 1 { r = \"b\" } else { r = \"c\" }";
    assert_eq!(global(src, "r"), Variant::Str("b".into()));
}

#[test]
fn match_runs_the_first_arm_with_an_equal_value() {
    let src = "fn name(n) {\n match n {\n 0 { return \"none\" }\n 1, 2 { return \"few\" }\n \
               else { return \"many\" }\n }\n}\nlet r = [name(0), name(2), name(2.0), name(9)]\n\
               let kept = \"x\"\nmatch \"a\" { \"b\" { kept = \"y\" } }\n";
    let vm = run(src).unwrap();
    let said = ["none", "few", "few", "many"];
    assert_eq!(
        vm.global("r"),
        Some(&Variant::Array(
            said.iter().map(|s| Variant::from(*s)).collect()
        ))
    );
    assert_eq!(vm.global("kept"), Some(&Variant::from("x")));
    assert!(Script::parse("match 1 { else { } 2 { } }").is_err());
    assert!(Script::parse("match 1 { 2 { }").is_err());
}

#[test]
fn arrays_dictionaries_and_strings() {
    let src = "let a = [1, 2, 3]\na[1] = 20\na[2] += 5\nlet d = {\"k\": [0, 0]}\n\
               d[\"k\"][1] = 9\nd[\"new\"] = 1\nlet n = len(a) + len(d)\nlet s = \"ab\" + \"c\"";
    let vm = run(src).unwrap();
    assert_eq!(
        vm.global("a"),
        Some(&Variant::Array(vec![
            Variant::Int(1),
            Variant::Int(20),
            Variant::Int(8)
        ]))
    );
    assert_eq!(vm.global("n"), Some(&Variant::Int(5)));
    assert_eq!(vm.global("s"), Some(&Variant::Str("abc".into())));
}

#[test]
fn values_are_copied_not_shared() {
    let src = "let a = [1]\nlet b = a\nb[0] = 2\n";
    let vm = run(src).unwrap();
    assert_eq!(vm.global("a"), Some(&Variant::Array(vec![Variant::Int(1)])));
}

#[test]
fn functions_see_globals_but_not_caller_locals() {
    let src = "let g = 10\nfn f() { return g }\nfn h() { let local = 1\n return f() }\nlet r = h()";
    assert_eq!(global(src, "r"), Variant::Int(10));
    let err = run("fn f() { return local }\nfn h() { let local = 1\n return f() }\nlet r = h()")
        .err()
        .unwrap();
    assert!(err.message.contains("not defined"));
}

#[test]
fn vectors() {
    let src = "let v = vec2(1, 2) * 3 + vec2(1, 1)\nlet x = v[0]";
    assert_eq!(global(src, "x"), Variant::Float(4.0));
    let src = "let v = -vec3(1, 2, 3) * 2 + vec3(1, 1, 1) / 2 - vec3(0, 0, 1)\nlet x = v[2]\nlet s = str(v)";
    assert_eq!(global(src, "x"), Variant::Float(-6.5));
    assert_eq!(global(src, "s"), Variant::Str("(-1.5, -3.5, -6.5)".into()));
    for wrong in [
        "vec3(1, 2)",
        "vec3(1, 2, nil)",
        "vec3(1, 2, 3)[3]",
        "vec3(1, 2, 3) + vec2(1, 2)",
        "vec3(1, 2, 3) / 0",
    ] {
        let script = Script::parse(&format!("let x = {wrong}")).unwrap();
        assert!(Vm::new(script).run(&mut Counter(0)).is_err(), "{wrong}");
    }
}

struct Counter(i64);

impl Host for Counter {
    fn call(&mut self, name: &str, args: &[Variant]) -> Option<Result<Variant, String>> {
        match (name, args) {
            ("bump", [Variant::Int(n)]) => {
                self.0 += n;
                Some(Ok(Variant::Int(self.0)))
            }
            ("fail", _) => Some(Err("host said no".into())),
            _ => None,
        }
    }
}

#[test]
fn host_functions_and_calling_script_functions() {
    let script = Script::parse("fn tick(n) { return bump(n) * 2 }\nlet unused = 0").unwrap();
    let mut vm = Vm::new(script);
    let mut host = Counter(0);
    vm.run(&mut host).unwrap();
    assert_eq!(
        vm.call("tick", &[Variant::Int(5)], &mut host),
        Ok(Variant::Int(10))
    );
    assert_eq!(host.0, 5);
    assert!(vm.call("nope", &[], &mut host).is_err());
    assert!(vm.call("tick", &[], &mut host).is_err());
    let script = Script::parse("fail()").unwrap();
    let err = Vm::new(script).run(&mut host).unwrap_err();
    assert_eq!(err.message, "host said no");
    let err = run("missing()").err().unwrap();
    assert!(err.message.contains("unknown function"));
}

#[test]
fn errors_name_the_line() {
    let err = run("let a = 1\nlet b = a / 0").err().unwrap();
    assert_eq!(err.line, 2);
    assert!(err.message.contains("division by zero"));
    let err = Script::parse("let = 1").unwrap_err();
    assert_eq!(err.line, 1);
    assert!(run("let a = 9223372036854775807 + 1").is_err());
    assert!(run("let a = [1][5]").is_err());
    assert!(run("x = 1").is_err());
}

#[test]
fn runaway_scripts_are_stopped() {
    let err = run("while true { }").err().unwrap();
    assert!(err.message.contains("too long"));
    let err = run("fn f() { return f() }\nlet x = f()").err().unwrap();
    assert!(err.message.contains("nested too deeply"));
    assert!(run("let a = range(100000000)").is_err());
    let mut src = String::from("let s = \"xxxxxxxxxx\"\n");
    for _ in 0..20 {
        src.push_str("s = s + s\n");
    }
    assert!(run(&src).is_err());
}

#[test]
fn hostile_source_never_panics() {
    let good = "fn f(a, b) {\n let x = [1, {\"k\": 2}]\n if a < b { return x[1][\"k\"] }\n \
                while false { }\n return -a\n}\nlet r = f(1, 2) # comment\n";
    for n in 0..good.len() {
        if good.is_char_boundary(n) {
            let _ = Script::parse(&good[..n]);
        }
    }
    // Deep nesting is refused, not recursed into.
    let deep = format!("let a = {}1{}", "(".repeat(5000), ")".repeat(5000));
    assert!(Script::parse(&deep).is_err());
    let deep = format!("let a = {}1", "-".repeat(5000));
    assert!(Script::parse(&deep).is_err());
    assert!(Script::parse("let a = \"unterminated").is_err());
    assert!(Script::parse("let a = 99999999999999999999").is_err());
    assert!(Script::parse("\u{0}").is_err());
}

#[test]
fn globals_persist_between_calls() {
    let script = Script::parse("let hits = 0\nfn hit() { hits += 1\n return hits }").unwrap();
    let mut vm = Vm::new(script);
    vm.run(&mut NoHost).unwrap();
    vm.call("hit", &[], &mut NoHost).unwrap();
    assert_eq!(vm.call("hit", &[], &mut NoHost), Ok(Variant::Int(2)));
    vm.set_global("hits", Variant::Int(100));
    assert_eq!(vm.call("hit", &[], &mut NoHost), Ok(Variant::Int(101)));
}

#[test]
fn deep_calls_inside_deep_expressions_fit_in_a_small_stack() {
    // The worst case for Rust stack use: every call level nests expressions to the parse limit.
    let nest = 30;
    let src = format!(
        "fn f(n) {{ return {}f(n + 1){} }}\nlet x = f(0)",
        "(-".repeat(nest),
        ")".repeat(nest)
    );
    let handle = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || run(&src).err().map(|e| e.message))
        .unwrap();
    let message = handle.join().unwrap().unwrap();
    assert!(message.contains("nested too deeply"), "{message}");
}

#[test]
fn a_dot_reads_and_writes_components_and_keys() {
    let src = "let v = vec2(1, 2)\nv.x = 5\nv.y += 0.5\nlet s = v.x + v.y\n\
               let w = vec3(1, 2, 3)\nw.z *= 2\nlet d = {\"hp\": 10, \"at\": vec2(0, 0)}\n\
               d.hp -= 3\nd.at.x = 4\nd.new = d.hp\nlet n = d.new + d.at.x\n\
               let l = [vec2(1, 1)]\nl[0].y = 9\nlet y = l[0].y";
    let vm = run(src).unwrap();
    assert_eq!(vm.global("s"), Some(&Variant::Float(7.5)));
    assert_eq!(vm.global("n"), Some(&Variant::Float(11.0)));
    assert_eq!(vm.global("y"), Some(&Variant::Float(9.0)));
    assert_eq!(
        vm.global("w"),
        Some(&Variant::Vec3(orbe_math::Vec3::new(1.0, 2.0, 6.0)))
    );
    assert!(run("let v = vec2(1, 2)\nlet z = v.z").is_err());
    assert!(run("let v = vec2(1, 2)\nv.x = \"a\"").is_err());
    assert!(run("let n = 1\nn.x = 2").is_err());
    assert!(Script::parse("let a = b.").is_err());
    assert!(Script::parse("let a = b.1").is_err());
}

#[test]
fn the_maths_a_game_needs() {
    let src = "let a = vec2(3, 4)\nlet l = length(a)\nlet n = normalized(a).x\n\
               let d = distance(a, vec2(0, 0))\nlet m = lerp(0, 10, 0.5)\n\
               let v = lerp(vec2(0, 0), a, 2).y\nlet c = clamp(12, 0, 10) + clamp(-1, 0, 10)\n\
               let s = sign(-3) + round(2.5)\nlet p = dot(a, a) + atan2(0, 1) + PI - PI";
    let vm = run(src).unwrap();
    let value = |n| vm.global(n).cloned().unwrap();
    assert_eq!(value("l"), Variant::Float(5.0));
    assert_eq!(value("d"), Variant::Float(5.0));
    assert_eq!(value("m"), Variant::Float(5.0));
    assert_eq!(value("v"), Variant::Float(8.0));
    assert_eq!(value("c"), Variant::Int(10));
    assert_eq!(value("s"), Variant::Float(2.0));
    assert_eq!(value("p"), Variant::Float(25.0));
    assert!(matches!(value("n"), Variant::Float(x) if (x - 0.6).abs() < 1e-6));
    assert_eq!(
        global("let x = length(normalized(vec2(0, 0)))", "x"),
        Variant::Float(0.0)
    );
    assert!(run("let x = lerp(1, vec2(1, 1), 0.5)").is_err());
    assert!(run("let x = distance(1, 2)").is_err());
}

#[test]
fn a_breakpoint_reports_what_was_seen_and_the_script_goes_on() {
    let source = "let total = 1\nfn f(n) {\n    let twice = n * 2\n    total += twice\n    return total\n}\n";
    let mut vm = Vm::new(Script::parse(source).unwrap());
    vm.set_breakpoints([4].into_iter().collect());
    vm.run(&mut NoHost).unwrap();
    assert_eq!(vm.take_stop(), None);
    assert_eq!(
        vm.call("f", &[Variant::Int(5)], &mut NoHost),
        Ok(Variant::Int(11))
    );
    let stop = vm.take_stop().unwrap();
    assert_eq!(stop.line, 4);
    let names: Vec<&str> = stop.variables.iter().map(|v| v.0.as_str()).collect();
    assert_eq!(names, ["n", "twice", "total"]);
    assert_eq!(stop.variables[2].1, Variant::Int(1));
    // The line after it was kept too, with what it saw.
    assert_eq!(stop.after.len(), 1);
    assert_eq!(stop.after[0].line, 5);
    assert_eq!(stop.after[0].variables[2].1, Variant::Int(11));
}

#[test]
fn the_steps_kept_after_a_breakpoint_are_bounded() {
    let source =
        "let i = 0\nlet all = []\nwhile i < 500 {\n    all = append(all, i)\n    i += 1\n}\n";
    let mut vm = Vm::new(Script::parse(source).unwrap());
    vm.set_breakpoints([4].into_iter().collect());
    vm.run(&mut NoHost).unwrap();
    let stop = vm.take_stop().unwrap();
    assert_eq!(stop.after.len(), 200);
    let mut seen = stop.after.iter().flat_map(|s| &s.variables);
    assert!(seen.all(|v| !matches!(&v.1, Variant::Array(a) if a.len() > 64)));
}

#[test]
fn texts_and_lists_are_searched_cut_and_sorted() {
    let src = r#"
let a = split("pera,uva,higo", ",")
let b = join(sort(a), " ")
let c = upper(slice(b, 0, 4)) + "|" + slice(b, -3)
let d = [find(a, "uva"), find("añoño", "ño"), find(a, "kiwi")]
let e = remove(insert([1, 3], 1, 2), 0)
let f = reverse(sort([3, 1.5, 2]))
let g = replace(trim("  la la  "), "la", "si")
let h = [has(a, "higo"), has("hola", "ol"), starts_with("hola", "ho"), ends_with("hola", "x")]
"#;
    let text = |s: &str| Variant::Str(s.into());
    let int = Variant::Int;
    assert_eq!(global(src, "b"), text("higo pera uva"));
    assert_eq!(global(src, "c"), text("HIGO|uva"));
    assert_eq!(
        global(src, "d"),
        Variant::Array(vec![int(1), int(1), int(-1)])
    );
    assert_eq!(global(src, "e"), Variant::Array(vec![int(2), int(3)]));
    assert_eq!(
        global(src, "f"),
        Variant::Array(vec![int(3), int(2), Variant::Float(1.5)])
    );
    assert_eq!(global(src, "g"), text("si si"));
    let yes = Variant::Bool;
    assert_eq!(
        global(src, "h"),
        Variant::Array(vec![yes(true), yes(true), yes(true), yes(false)])
    );
    for bad in [
        r#"sort([1, "a"])"#,
        "remove([1], 5)",
        r#"split("a", "")"#,
        r#"upper(3)"#,
    ] {
        assert!(run(bad).is_err(), "{bad}");
    }
}

#[test]
fn classes_make_objects_with_fields_methods_and_a_base() {
    let src = "class Enemy {\n let health = 10\n let name = \"orc\"\n \
               fn hit(damage) { self.health -= damage\n return self.health }\n \
               fn kind() { return \"enemy\" }\n fn say() { return self.kind() }\n}\n\
               class Boss extends Enemy {\n let phase = 1\n \
               fn init(health) { self.health = health }\n fn kind() { return \"boss\" }\n}\n\
               let a = Enemy()\nlet left = a.hit(3)\nlet b = a\nb.hit(1)\n\
               let foes = [Boss(50)]\nfoes[0].hit(5)\n\
               let r = [left, a.health, b.health, foes[0].health, foes[0].phase, foes[0].say(), a.say(), a[\"class\"]]";
    let vm = run(src).unwrap();
    let int = Variant::Int;
    let text = |t: &str| Variant::Str(t.into());
    assert_eq!(
        vm.global("r"),
        Some(&Variant::Array(vec![
            int(7),
            int(7),
            int(6),
            int(45),
            int(1),
            text("boss"),
            text("enemy"),
            text("Enemy"),
        ]))
    );
}

#[test]
fn mistakes_with_classes_are_said() {
    let said = |src: &str| run(src).map(|_| ()).unwrap_err().message;
    assert_eq!(
        said("class A { }\nlet a = A(1)"),
        "`A` has no `init`, so it takes no arguments"
    );
    assert_eq!(said("class A { }\nA().jump()"), "`A` has no method `jump`");
    assert_eq!(said("let n = 1\nn.jump()"), "a int has no method `jump`");
    assert_eq!(said("class A extends B { }\nA()"), "unknown class `B`");
    assert_eq!(
        said("class A extends B { }\nclass B extends A { }\nA()"),
        "classes extend each other"
    );
    assert_eq!(
        said("class A { fn f() { self.f() } }\nA().f()"),
        "calls are nested too deeply"
    );
}

#[test]
fn game_maths_is_at_hand() {
    let number = |expr: &str| match global(&format!("let x = {expr}"), "x") {
        Variant::Float(x) => x,
        other => panic!("{other:?}"),
    };
    assert_eq!(number("move_toward(0, 10, 3)"), 3.0);
    assert_eq!(number("snapped(17, 5)"), 15.0);
    assert_eq!(number("wrap(370, 0, 360)"), 10.0);
    assert_eq!(number("smoothstep(0, 10, 5)"), 0.5);
    assert_eq!(number("round(rad_to_deg(pi()))"), 180.0);
    assert_eq!(number("log(exp(2))"), 2.0);
}

#[test]
fn texts_are_put_together() {
    let text = |expr: &str| match global(&format!("let x = {expr}"), "x") {
        Variant::Str(s) => s,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        text("format(\"{1}: {0} {9} {\", [7, \"Ana\"])"),
        "Ana: 7 {9} {"
    );
    assert_eq!(text("pad_zeros(-7, 3)"), "-007");
    assert_eq!(text("repeat(\"ab\", 3)"), "ababab");
    assert!(run("repeat(\"ab\", 100000000)").is_err());
}

#[test]
fn an_angle_goes_the_short_way_round() {
    assert_eq!(
        global(
            "let out = round(rad_to_deg(lerp_angle(deg_to_rad(350), deg_to_rad(10), 0.5)))",
            "out"
        ),
        Variant::Float(360.0)
    );
}
