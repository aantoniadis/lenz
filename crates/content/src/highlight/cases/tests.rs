use super::*;

/// The unit named `name` on lines `lines` of `text`, read on this thread.
fn unit(lang: Language, text: &str, lines: (u32, u32), name: &str) -> Unit {
    unit_while(lang, Arc::from(text), lines, name.to_owned(), || true).expect("the unit is found")
}

fn variants(lang: Language, text: &str, name: &str) -> Option<Vec<String>> { variants_while(lang, Arc::from(text), name.to_owned(), || true) }

/// A branch in one line: `speed@2: Is[Speed.PICKUP] 3-3 | Otherwise 5-6`; constants are bare, other values `~x`.
fn shown(branch: &Branch) -> String {
    let values = |v: &[Value]| v.iter().map(|v| if v.constant { v.text.clone() } else { format!("~{}", v.text) }).collect::<Vec<_>>().join(",");
    let arms: Vec<String> = branch.arms.iter().map(|arm| {
        let test = match &arm.test {
            Test::Is(v) => format!("Is[{}]", values(v)),
            Test::IsNot(v) => format!("IsNot[{}]", values(v)),
            other => format!("{other:?}"),
        };
        let lines = arm.lines.map_or_else(|| "-".to_owned(), |(a, b)| format!("{a}-{b}"));
        format!("{test} {lines}{}", if arm.jumps { " jumps" } else { "" })
    }).collect();
    format!("{}@{}{}: {}", branch.subject, branch.line, if branch.falls_through { " falls" } else { "" }, arms.join(" | "))
}

fn branches(unit: &Unit) -> Vec<String> { unit.branches.iter().map(shown).collect() }

fn typed(name: &str, ty: Option<&str>, choices: &[&str]) -> Typed {
    Typed { name: name.into(), ty: ty.map(str::to_owned), choices: choices.iter().map(|c| (*c).to_owned()).collect() }
}

#[test]
fn python_reads_typed_parameters_ifs_in_tests_and_match() {
    let text = "\
from enum import Enum, auto

class Speed(Enum):
    PICKUP = 1
    EXPRESS = auto()
    _hidden = 3

def cost(order, speed: Speed, fast: bool = False, mode: Literal['a', 'b'] = 'a', *rest, debug=True):
    base = order.weight
    if speed == Speed.PICKUP:
        return 0
    elif speed in (Speed.EXPRESS, Speed.SLOW):
        base = base * 2
    else:
        base = base + 1
    if not fast:
        base += 1
    if fast and debug:
        base -= 1
    match speed:
        case Speed.PICKUP | Speed.EXPRESS:
            base = 0
        case other:
            base = 1
    match mode:
        case 'a', 'b':
            pass
    return base
";
    let found = unit(Language::Python, text, (7, 27), "cost");
    assert_eq!(found.parameters, [
        typed("order", None, &[]),
        typed("speed", Some("Speed"), &[]),
        typed("fast", Some("bool"), &["True", "False"]),
        typed("mode", Some("Literal"), &["'a'", "'b'"]),
        typed("debug", None, &["True", "False"]),
    ]);
    assert_eq!(branches(&found), [
        "speed@9: Is[Speed.PICKUP] 10-10 jumps | Is[Speed.EXPRESS,Speed.SLOW] 12-12 | Otherwise 14-14",
        "fast@15: Falsy 16-16",
        "speed@19: Is[Speed.PICKUP,Speed.EXPRESS] 21-21 | Otherwise 23-23",
        "mode@24: Other 26-26",
    ], "`fast and debug` tests two names; `case 'a', 'b'` is a sequence");
    assert_eq!(variants(Language::Python, text, "Speed"), Some(vec!["Speed.PICKUP".into(), "Speed.EXPRESS".into()]));
    assert_eq!(variants(Language::Python, text, "Order"), None);
}

#[test]
fn ruby_reads_defaults_if_elsif_unless_and_case() {
    let text = "\
class Shipping
  def cost(order, speed, express: false)
    if speed == :pickup
      return 0
    elsif speed != :freight
      order.weight
    else
      raise 'no'
    end
    unless express
      order.total
    end
    case speed
    when :a, :b
      1
    when 1..3
      2
    else
      3
    end
    return 4 unless express
  end
end
";
    let found = unit(Language::Ruby, text, (1, 21), "cost");
    assert_eq!(found.parameters, [typed("order", None, &[]), typed("speed", None, &[]), typed("express", None, &["true", "false"])]);
    assert_eq!(branches(&found), [
        "speed@2: Is[:pickup] 3-3 jumps | IsNot[:freight] 5-5 | Otherwise 7-7",
        "express@9: Falsy 10-10",
        "speed@12: Is[:a,:b] 14-14 | Other 16-16 | Otherwise 18-18",
    ], "a modifier unless shares its line with the test");
}

#[test]
fn rust_reads_types_if_chains_matches_and_enum_variants() {
    let text = "\
enum Speed { Pickup, Express(u8), Slow { x: u8 } }

fn cost(order: &Order, mut speed: Speed, fast: bool) -> u32 {
    if speed == Speed::Pickup {
        return 0;
    } else if !fast {
        speed = Speed::Slow { x: 1 };
    } else {
        order.weight;
    }
    match speed {
        Speed::Pickup | Speed::Express(_) => {
            1
        }
        Speed::Slow { .. } if fast => 2,
        other => {
            3
        }
    }
}
";
    let found = unit(Language::Rust, text, (2, 19), "cost");
    assert_eq!(found.parameters, [typed("order", Some("Order"), &[]), typed("speed", Some("Speed"), &[]), typed("fast", Some("bool"), &["true", "false"])]);
    assert_eq!(branches(&found), [
        "speed@3: Is[Speed::Pickup] 4-4 jumps | Other 6-6 | Otherwise 8-8",
        "speed@10: Other 12-12 | Other - | Otherwise 16-16",
    ], "`!fast` tests another name; `Speed::Express(_)` binds, so the first arm is unknown");
    assert_eq!(variants(Language::Rust, text, "Speed"), Some(vec!["Speed::Pickup".into(), "Speed::Express".into(), "Speed::Slow".into()]));
}

#[test]
fn java_reads_switch_groups_rules_and_enum_constants() {
    let text = "\
enum Speed { PICKUP, EXPRESS(2), SLOW; Speed() {} Speed(int x) {} }

class Shipping {
  double cost(Order o, Speed s, boolean fast) {
    if (s == Speed.PICKUP) {
      return 0;
    } else if (s != Speed.SLOW) {
      o.weight();
    }
    switch (s) {
      case PICKUP:
        a();
      case EXPRESS:
        b();
        break;
      default:
        c();
    }
    return switch (s) {
      case PICKUP, SLOW -> {
        yield 1;
      }
      default -> 2;
    };
  }
}
";
    let found = unit(Language::Java, text, (3, 24), "cost");
    assert_eq!(found.parameters, [typed("o", Some("Order"), &[]), typed("s", Some("Speed"), &[]), typed("fast", Some("boolean"), &["true", "false"])]);
    assert_eq!(branches(&found), [
        "s@4: Is[Speed.PICKUP] 5-5 jumps | IsNot[Speed.SLOW] 7-7",
        "s@9 falls: Is[PICKUP] 11-11 | Is[EXPRESS] 13-14 jumps | Otherwise 16-16",
        "s@18: Is[PICKUP,SLOW] 20-20 | Otherwise -",
    ]);
    assert_eq!(variants(Language::Java, text, "Speed"), Some(vec!["Speed.PICKUP".into(), "Speed.EXPRESS".into(), "Speed.SLOW".into()]));
}

#[test]
fn kotlin_reads_defaults_ifs_and_when() {
    let text = "\
enum class Speed { PICKUP, EXPRESS(2); }

fun cost(o: Order, s: Speed?, fast: Boolean = false, debug = true): Int {
    if (s == Speed.PICKUP) {
        return 0
    } else {
        o.weight()
    }
    when (s) {
        Speed.PICKUP, Speed.EXPRESS -> {
            1
        }
        else -> {
            2
        }
    }
    return 1
}
";
    let found = unit(Language::Kotlin, text, (2, 17), "cost");
    assert_eq!(&found.parameters[..3], [typed("o", Some("Order"), &[]), typed("s", Some("Speed"), &[]), typed("fast", Some("Boolean"), &["true", "false"])]);
    assert_eq!(branches(&found), [
        "s@3: Is[Speed.PICKUP] 4-4 jumps | Otherwise 6-6",
        "s@8: Is[Speed.PICKUP,Speed.EXPRESS] 10-10 | Otherwise 13-13",
    ]);
    assert_eq!(variants(Language::Kotlin, text, "Speed"), Some(vec!["Speed.PICKUP".into(), "Speed.EXPRESS".into()]));
}

#[test]
fn typescript_and_javascript_read_unions_enums_and_switches() {
    let text = "\
enum Speed { Pickup, Express = 2 }
type Mode = 'a' | 'b';

function cost(o: Order, s: Speed, mode: 'a' | 'b', kind: Mode, fast = false) {
  if (s === Speed.Pickup) {
    return 0;
  } else if (!fast) {
    x();
  }
  switch (mode) {
    case 'a':
      y();
      break;
    default:
      z();
  }
}
";
    let found = unit(Language::TypeScript, text, (3, 16), "cost");
    assert_eq!(found.parameters, [
        typed("o", Some("Order"), &[]), typed("s", Some("Speed"), &[]), typed("mode", None, &["'a'", "'b'"]),
        typed("kind", Some("Mode"), &[]), typed("fast", None, &["true", "false"]),
    ]);
    assert_eq!(branches(&found), [
        "s@4: Is[Speed.Pickup] 5-5 jumps | Other 7-7",
        "mode@9 falls: Is['a'] 11-12 jumps | Otherwise 14-14",
    ]);
    assert_eq!(variants(Language::TypeScript, text, "Speed"), Some(vec!["Speed.Pickup".into(), "Speed.Express".into()]));
    assert_eq!(variants(Language::TypeScript, text, "Mode"), Some(vec!["'a'".into(), "'b'".into()]));
    let js = "const cost = (order, fast = true) => {\n  if (fast) {\n    return 1;\n  }\n  return 2;\n};\n";
    let found = unit(Language::JavaScript, js, (0, 5), "cost");
    assert_eq!(found.parameters, [typed("order", None, &[]), typed("fast", None, &["true", "false"])]);
    assert_eq!(branches(&found), ["fast@1: Truthy 2-2 jumps"]);
}

#[test]
fn bash_reads_tests_and_case_patterns() {
    let text = "\
ship() {
  if [ \"$1\" = \"fast\" ]; then
    echo a
  elif [[ $1 == slow ]]; then
    echo b
  else
    echo c
  fi
  case \"$mode\" in
    fast|quick)
      echo f
      ;;
    sl*)
      echo s
      ;&
    *)
      echo o
      ;;
  esac
}
";
    let found = unit(Language::Bash, text, (0, 19), "ship");
    assert!(found.parameters.is_empty());
    assert_eq!(branches(&found), [
        "1@1: Is[\"fast\"] 2-2 | Is[slow] 4-4 | Otherwise 6-6",
        "mode@8 falls: Is[fast,quick] 10-10 jumps | Other 13-13 | Otherwise 16-16 jumps",
    ]);
}

#[test]
fn nested_functions_and_missing_units_are_left_alone() {
    let text = "def outer(speed):\n    def inner(speed):\n        if speed == 1:\n            pass\n    return inner\n";
    assert!(unit(Language::Python, text, (0, 4), "outer").branches.is_empty(), "the inner function's branches test its own parameter");
    assert!(unit_while(Language::Python, Arc::from(text), (0, 4), "missing".into(), || true).is_none());
    assert!(unit_while(Language::Json, Arc::from("{}"), (0, 0), "x".into(), || true).is_none());
    assert!(unit_while(Language::Python, Arc::from(text), (0, 4), "outer".into(), || false).is_none(), "obsolete work stops");
}
