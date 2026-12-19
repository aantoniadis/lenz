use super::*;

/// The unit named `name` on lines `lines` of `text`, read on this thread.
fn unit(lang: Language, text: &str, lines: (u32, u32), name: &str) -> Unit {
    unit_while(lang, Arc::from(text), lines, Some(name.to_owned()), || true).expect("the unit is found")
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
    assert!(unit_while(Language::Python, Arc::from(text), (0, 4), Some("missing".into()), || true).is_none());
    assert!(unit_while(Language::Json, Arc::from("{}"), (0, 0), Some("x".into()), || true).is_none());
    assert!(unit_while(Language::Python, Arc::from(text), (0, 4), Some("outer".into()), || false).is_none(), "obsolete work stops");
}

/// The class named `name` on lines `lines` of `text`, read on this thread.
fn class(lang: Language, text: &str, lines: (u32, u32), name: &str) -> Class {
    class_while(lang, Arc::from(text), lines, name.to_owned(), || true).expect("the class is found")
}

/// A class's state in lines: fields `name:Type[choices]`, writes `field=value`, methods `name@a-b`, branches.
fn state(class: &Class) -> Vec<String> {
    let mut out: Vec<String> = class.fields.iter().map(|f| format!("field {}:{}[{}]", f.name, f.ty.as_deref().unwrap_or("?"), f.choices.join(","))).collect();
    out.extend(class.writes.iter().map(|(f, v)| format!("write {f}={}", v.text)));
    out.extend(class.methods.iter().map(|(m, (a, b))| format!("method {m}@{a}-{b}")));
    out.extend(class.branches.iter().map(shown));
    out.push(format!("lines {}-{}", class.lines.0, class.lines.1));
    out
}

#[test]
fn ruby_python_and_bash_classes_read_fields_writes_and_branches_per_method() {
    let ruby = "class Order\n  def initialize\n    @status = :new\n    total = 1\n  end\n\n  def pay\n    @status = :paid if @status == :new\n  end\n\n  def ship\n    case @status\n    when :paid then @status = :shipped\n    else raise 'no'\n    end\n  end\nend\n";
    assert_eq!(state(&class(Language::Ruby, ruby, (0, 16), "Shop::Order")), [
        "write status=:new", "write status=:paid", "write status=:shipped",
        "method initialize@1-4", "method pay@6-8", "method ship@10-15",
        "status@11: Is[:paid] - | Otherwise -", "lines 0-16",
    ], "`total = 1` is a local; a module path names the class by its last part");
    let python = "class Order:\n    status: Status = Status.NEW\n    count: int\n\n    def pay(self):\n        local = 1\n        if self.status == Status.NEW:\n            self.status = Status.PAID\n\n    def ship(self):\n        if self.status != Status.PAID:\n            raise ValueError()\n        self.status = Status.SHIPPED\n";
    assert_eq!(state(&class(Language::Python, python, (0, 12), "Order")), [
        "field status:Status[]", "field count:int[]",
        "write status=Status.NEW", "write status=Status.PAID", "write status=Status.SHIPPED",
        "method pay@4-7", "method ship@9-12",
        "status@6: Is[Status.NEW] 7-7", "status@10: IsNot[Status.PAID] 11-11 jumps", "lines 0-12",
    ]);
    let bash = "STATE=new\n\npay() {\n  if [ \"$STATE\" = new ]; then\n    STATE=paid\n  fi\n}\n\nship() {\n  case \"$STATE\" in\n    paid) STATE=shipped ;;\n    *) exit 1 ;;\n  esac\n}\n";
    assert_eq!(state(&class(Language::Bash, bash, (0, 13), "orders.sh")), [
        "write STATE=new", "write STATE=paid", "write STATE=shipped",
        "method pay@2-6", "method ship@8-13",
        "STATE@3: Is[new] 4-4", "STATE@9 falls: Is[paid] - jumps | Otherwise - jumps", "lines 0-13",
    ], "a Bash file is its own module; `$STATE` is a variable though capitalised");
}

#[test]
fn java_and_kotlin_classes_read_typed_fields_initialisers_and_constructor_defaults() {
    let java = "class Order {\n    private Status status = Status.NEW;\n    private boolean paid;\n\n    void pay() {\n        if (status == Status.NEW) {\n            this.status = Status.PAID;\n            paid = true;\n        }\n    }\n\n    void ship() {\n        switch (status) {\n            case PAID: status = Status.SHIPPED; break;\n            default: throw new IllegalStateException();\n        }\n    }\n}\n";
    assert_eq!(state(&class(Language::Java, java, (0, 17), "Order")), [
        "field status:Status[]", "field paid:boolean[true,false]",
        "write status=Status.NEW", "write status=Status.PAID", "write paid=true", "write status=Status.SHIPPED",
        "method pay@4-9", "method ship@11-16",
        "status@5: Is[Status.NEW] 6-7", "status@12 falls: Is[PAID] - jumps | Otherwise - jumps", "lines 0-17",
    ]);
    let kotlin = "class Order(var status: Status = Status.NEW, val id: Int) {\n    var paid: Boolean = false\n\n    fun pay() {\n        if (status == Status.NEW) {\n            status = Status.PAID\n            this.paid = true\n        }\n    }\n\n    fun ship() {\n        when (status) {\n            Status.PAID -> status = Status.SHIPPED\n            else -> throw IllegalStateException()\n        }\n    }\n}\n";
    assert_eq!(state(&class(Language::Kotlin, kotlin, (0, 16), "Order")), [
        "field status:Status[]", "field id:Int[]", "field paid:Boolean[true,false]",
        "write status=Status.NEW", "write paid=false", "write status=Status.PAID", "write paid=true", "write status=Status.SHIPPED",
        "method pay@3-8", "method ship@10-15",
        "status@4: Is[Status.NEW] 5-6", "status@11: Is[Status.PAID] - | Otherwise - jumps", "lines 0-16",
    ]);
}

#[test]
fn typescript_javascript_and_rust_classes_read_fields_and_writes() {
    let typescript = "class Order {\n  status: Status = Status.New;\n  paid: boolean;\n\n  pay() {\n    if (this.status === Status.New) {\n      this.status = Status.Paid;\n      this.paid = true;\n    }\n  }\n\n  ship() {\n    switch (this.status) {\n      case Status.Paid: this.status = 'shipped'; break;\n      default: throw new Error();\n    }\n  }\n}\n";
    assert_eq!(state(&class(Language::TypeScript, typescript, (0, 17), "Order")), [
        "field status:Status[]", "field paid:boolean[true,false]",
        "write status=Status.New", "write status=Status.Paid", "write paid=true", "write status='shipped'",
        "method pay@4-9", "method ship@11-16",
        "status@5: Is[Status.New] 6-7", "status@12 falls: Is[Status.Paid] - jumps | Otherwise - jumps", "lines 0-17",
    ]);
    let javascript = "class Order {\n  status = 'new';\n\n  pay() {\n    let local = 1;\n    if (this.status === 'new') {\n      this.status = 'paid';\n    }\n  }\n}\n";
    assert_eq!(state(&class(Language::JavaScript, javascript, (0, 9), "Order")), [
        "write status='new'", "write status='paid'", "method pay@3-8", "status@5: Is['new'] 6-6", "lines 0-9",
    ]);
    let rust = "struct Order {\n    status: Status,\n    paid: bool,\n}\n\nimpl Order {\n    fn new() -> Self {\n        Order { status: Status::New, paid: false }\n    }\n\n    fn pay(&mut self) {\n        if self.status == Status::New {\n            self.status = Status::Paid;\n        }\n    }\n\n    fn ship(&mut self) {\n        match self.status {\n            Status::Paid => self.status = Status::Shipped,\n            _ => panic!(),\n        }\n    }\n}\n";
    assert_eq!(state(&class(Language::Rust, rust, (5, 22), "Order")), [
        "field status:Status[]", "field paid:bool[true,false]",
        "write status=Status::New", "write paid=false", "write status=Status::Paid", "write status=Status::Shipped",
        "method new@6-8", "method pay@10-14", "method ship@16-21",
        "status@11: Is[Status::New] 12-12", "status@17: Is[Status::Paid] - | Otherwise -", "lines 0-22",
    ], "an impl's fields are its struct's, beside it");
    let two = "struct Order {\n    status: Status,\n}\n\nimpl Order {\n    fn pay(&mut self) {\n        self.status = Status::Paid;\n    }\n}\n\nfn helper() {}\n\nimpl Default for Order {\n    fn default() -> Self {\n        Order { status: Status::New }\n    }\n}\n";
    assert_eq!(state(&class(Language::Rust, two, (0, 2), "Order")), [
        "field status:Status[]", "write status=Status::Paid", "write status=Status::New", "method pay@5-7", "method default@13-15", "lines 0-16",
    ], "a Rust type is its struct and every impl of it in the file, found from the struct's lines");
}

#[test]
fn a_nested_class_is_its_own_and_a_missing_class_is_none() {
    let text = "class Outer:\n    mode: str = 'a'\n\n    class Inner:\n        kind: str = 'b'\n\n        def go(self):\n            if self.kind == 'b':\n                pass\n\n    def run(self):\n        self.mode = 'c'\n";
    assert_eq!(state(&class(Language::Python, text, (0, 11), "Outer")), [
        "field mode:str[]", "write mode='a'", "write mode='c'", "method run@10-11", "lines 0-11",
    ]);
    assert_eq!(state(&class(Language::Python, text, (3, 3), "Inner")), [
        "field kind:str[]", "write kind='b'", "method go@6-8", "kind@7: Is['b'] 8-8", "lines 3-8",
    ]);
    assert_eq!(class_while(Language::Python, Arc::from(text), (0, 11), "Missing".to_owned(), || true), None);
    assert_eq!(class_while(Language::Python, Arc::from(text), (0, 11), "Outer".to_owned(), || false), None, "obsolete work stops");
}

#[test]
fn a_function_without_a_name_is_found_by_a_line_it_holds_and_called_by_what_takes_it() {
    let text = "\
const app = express();
app.get('/users', (req, res, next) => next(), async (req, res) => {
  if (kind === 'a') return rows.map((r) => {
    return r.id;
  });
});
app.use(async (req, res) => {
  res.end();
});
export const Card = memo((props: Props) => {
  return props.title;
}) as unknown as Wide;
const handlers = { save: () => {
  go();
} };
class Cart {
  constructor(total: number) {
    this.total = total;
  }
}
export default () => {
  stop();
};
";
    let at = |line| function_at_while(Language::TypeScript, Arc::from(text), line, || true).map(|f| (f.label, f.name, f.lines));
    let nameless = |label: &str, lines| Some((label.to_owned(), None, lines));
    assert_eq!(at(0), None);
    for line in [1, 2, 3, 5] { assert_eq!(at(line), nameless("app.get('/users')", (1, 5)), "line {line}"); }
    assert_eq!(at(7), nameless("app.use", (6, 8)));
    assert_eq!(at(10), nameless("Card", (9, 11)));
    assert_eq!(at(13), nameless("save", (12, 14)));
    assert_eq!(at(17), Some(("constructor".into(), Some("constructor".into()), (16, 18))));
    assert_eq!(at(21), nameless("function on line 21", (20, 22)));
    assert_eq!(function_at_while(Language::Ruby, Arc::from("get '/x' do\n  1\nend\n"), 1, || true), None);

    let found = unit_while(Language::TypeScript, Arc::from(text), (1, 5), None, || true).unwrap();
    assert_eq!(found.parameters.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["req", "res"], "the longer of the two on its line");
    assert_eq!(found.branches.iter().map(|b| b.subject.as_str()).collect::<Vec<_>>(), ["kind"]);
    assert!(unit_while(Language::Ruby, Arc::from("get '/x' do\n  1\nend\n"), (0, 2), None, || true).is_none());
}
