//! What is Kotlin's own of the frameworks it shares with Java ([`super::java`]): which class a file's `main` function is in, and
//! how its tests are named. A Kotlin file may hold several classes, called anything, in any folder; and a test's name may hold
//! spaces and commas.

use std::path::Path;

use lenz_content::highlight::{Language, TestItem, TestKind, Want, parse_with};

use super::{Configuration, OpenFile, Value, frameworks::{CWD, ENV, Field, Framework, Icon, Input, NAME, Part, args}, head, java::{VM_ARGS, application, builds, class_name, source_set, test_file, words}};
use crate::test_run::{Selector, Target};

pub static KOTLIN: Framework = Framework {
    id: "kotlin",
    label: "Kotlin application",
    heading: "Application",
    icon: Icon::Terminal,
    fields: &[NAME, Field::new("main_class", "Main class", "shop.MainKt, for a main function in Main.kt", Input::Text, Part::What).needed("A Kotlin application needs its main class"), args("Program arguments"), ENV, VM_ARGS, CWD],
    line: |c| format!("java{} {}", words(c.list("vm_args")), c.text("main_class").unwrap_or_default()),
    plan: |c, place| {
        builds::of(&place.cwd, &place.root).ok_or(NO_BUILD)?;
        application(c, place)
    },
    tests: None,
};

const NO_BUILD: &str = "Kotlin runs through Maven or Gradle, and there is no pom.xml or build.gradle here";
/// The most read of a file for its tests.
const SOURCE: u64 = 4 << 20;

/// Whether the file at `path` is Kotlin's: `Main.kt`, no script.
pub(crate) fn is(path: &str) -> bool { path.ends_with(".kt") }

/// The package that a Kotlin file with this text is in, without backticks; none for the one without a name.
pub(crate) fn package(text: &str) -> Option<String> {
    let line = text.lines().find_map(|l| l.trim_start().strip_prefix("package "))?;
    Some(line.split([';', '/']).next().unwrap_or(line).replace('`', "").trim().to_owned())
}

/// The name of the class or object that a line declares: `Cart` of `internal data class Cart(`.
pub(crate) fn declared(line: &str) -> Option<&str> {
    if line.starts_with(['/', '*']) { return None }
    let after = ["class ", "object ", "interface "].iter().filter_map(|word| line.match_indices(word).find(|(at, _)| line.get(..*at).is_some_and(|b| b.is_empty() || b.ends_with(' ')))).min_by_key(|(at, _)| *at).and_then(|(at, word)| line.get(at + word.len()..))?.trim_start();
    let name = match after.strip_prefix('`') { Some(quoted) => quoted.split('`').next(), None => after.split(|c: char| !c.is_alphanumeric() && c != '_').next() };
    name.filter(|n| !n.is_empty())
}

/// The full name of the class whose `main` runs a file with this text: that of the file itself (`shop.MainKt`), or the class or
/// object with a `@JvmStatic` one where the file has none itself.
pub(crate) fn main_class(path: &str, text: &str) -> Option<String> {
    let full = |name: &str| match package(text).filter(|p| !p.is_empty()) { Some(package) => format!("{package}.{name}"), None => name.to_owned() };
    let (mut owner, mut is_static, mut inside) = (None, false, None);
    for line in text.lines() {
        let own = line.trim_start();
        if own.is_empty() || own.starts_with(['/', '*']) { continue }
        let top = own.len() == line.len();
        if top && let Some(name) = declared(own) { owner = Some(name) }
        is_static |= own.contains("@JvmStatic");
        let main = own.split_once("fun main").is_some_and(|(before, after)| after.trim_start().starts_with('(') && before.split_whitespace().all(|w| w.starts_with('@') || ["public", "internal", "suspend", "final"].contains(&w)));
        if main && top { return Some(full(&file_class(path, text))) }
        if main && is_static && inside.is_none() { inside = owner }
        is_static &= own.starts_with('@') && !own.contains("fun ");
    }
    inside.map(full)
}

/// The class that holds what stands in a file outside any class: `MainKt`, or the name that the file gives it.
fn file_class(path: &str, text: &str) -> String {
    let given = text.lines().filter(|l| l.trim_start().starts_with("@file:")).find_map(|l| l.split_once("JvmName(\"")?.1.split('"').next());
    if let Some(name) = given { return name.to_owned() }
    let stem = Path::new(path).file_stem().unwrap_or_default().to_string_lossy();
    let mut name: String = stem.chars().enumerate().flat_map(|(i, c)| {
        let c = if c.is_alphanumeric() || c == '_' || c == '$' { c } else { '_' };
        if i == 0 { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] }
    }).collect();
    if name.starts_with(|c: char| c.is_ascii_digit()) { name.insert(0, '_') }
    name + "Kt"
}

/// A file with a `main` function runs as the class that function is in, built first.
pub(super) fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    /// What [`OpenFile::text`] is cut to, nearly: the function may stand after it.
    const CUT: usize = 60 << 10;
    if file.path.ends_with(".kts") { return Some(Err("Lenz does not run Kotlin scripts yet")) }
    if !is(file.path) { return None }
    if test_file(file.path) { return Some(Err("This file holds tests: Run Tests in File runs them")) }
    let main = main_class(file.path, file.text).or_else(|| (file.text.len() >= CUT).then(|| main_class(file.path, &format!("{}\nfun main()", file.text))).flatten());
    let Some(main) = main else { return Some(Err("This file has no main function")) };
    if !file.manifest { return Some(Err(NO_BUILD)) }
    if source_set(file.path).is_some_and(|(set, _)| set != "main") { return Some(Err("Lenz runs the Kotlin programs of src/main, and this file is of another source set")) }
    Some(Ok(Configuration::new("Kotlin", &KOTLIN).with("main_class", Value::Text(main))))
}

/// The tests in a file, and the classes that hold them.
pub(crate) fn tests(file: &Path) -> Vec<TestItem> {
    let text = head(file, SOURCE).unwrap_or_default();
    parse_with(Language::Kotlin, text.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).map(|t| t.items).unwrap_or_default()
}

/// A target's names for a build tool, given the `tests` of its file: a test's or a class's, or for a whole file those of all its
/// classes with tests.
pub(super) fn target_names(target: &Target, tests: &[TestItem]) -> Vec<String> {
    let class = |name: &str| class_name(&target.file, name);
    let method = |name: &str| {
        let (of, own) = name.rsplit_once('.')?;
        // The rest of a compiled name follows an `internal` function's.
        let own = tests.iter().find(|t| t.name == name).and_then(|t| t.method.as_deref()).map_or_else(|| own.to_owned(), |begins| format!("{begins}*"));
        Some(format!("{}#{own}", class(of)))
    };
    match &target.selector {
        Some(Selector::Method(name) | Selector::Class(name)) => {
            // A case (`positive[2]`) has no name there: its function runs.
            let name = name.split('[').next().unwrap_or(name);
            // A result does not say which of them its name is, and both may begin with a capital.
            let is_class = tests.iter().find(|t| t.name == name).map_or(matches!(target.selector, Some(Selector::Class(_))), |t| t.kind == TestKind::Group);
            vec![(!is_class).then(|| method(name)).flatten().unwrap_or_else(|| class(name))]
        }
        _ => {
            let all: Vec<String> = tests.iter().filter(|t| t.parent.is_none()).map(|t| class(&t.name)).collect();
            // One that has its tests from another class is mostly called what its file is.
            if all.is_empty() { vec![class(&target.file.file_stem().unwrap_or_default().to_string_lossy())] } else { all }
        }
    }
}

/// What stands before `folder`, a folder of a source set as a package, in the package of a file there: a project may leave out the
/// folders that all its packages begin with.
pub(super) fn left_out<'a>(package: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() || package == folder { return Some(if folder.is_empty() { package } else { "" }) }
    package.strip_suffix(folder)?.strip_suffix('.')
}

/// Two parts of a package's name.
pub(super) fn joined(before: &str, after: &str) -> String { if before.is_empty() || after.is_empty() { format!("{before}{after}") } else { format!("{before}.{after}") } }

/// The text of a new test class, and how much of it stands before the caret. `imports`: where its `Test` and its assertions are.
pub(super) fn new_test(package: Option<&str>, imports: &[&str], name: &str) -> (String, usize) {
    let package = package.filter(|p| !p.is_empty()).map_or(String::new(), |p| format!("package {p}\n\n"));
    let imports: String = imports.iter().map(|i| format!("import {i}\n")).collect();
    let before = format!("{package}{imports}\nclass {name} {{\n    @Test\n    fun test() {{\n        ");
    (format!("{before}\n    }}\n}}\n"), before.len())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use super::super::{Env, Kind, Source, find, java::{self, JUNIT, tests::put}, open_file, parse};
    use crate::{semantics::provider::Settings, test_scaffold::NewTest};

    #[test]
    fn a_main_function_runs_by_its_files_class_or_the_one_it_is_in() {
        let main = |path: &str, text: &str| main_class(path, text);
        assert_eq!(main("src/main/kotlin/shop/Main.kt", "package shop\n\nfun main(args: Array<String>) {\n}\n").as_deref(), Some("shop.MainKt"));
        assert_eq!(main("cart-tools.kt", "// fun main()\npackage `in`.shop; // ours\nsuspend fun main() = run()\n").as_deref(), Some("in.shop.Cart_toolsKt"));
        assert_eq!(main("2d.kt", "fun main() {}").as_deref(), Some("_2dKt"));
        assert_eq!(main("Main.kt", "@file:JvmName(\"Shop\")\n\npackage shop\n\n@Suppress(\"x\")\nfun main() {}\n").as_deref(), Some("shop.Shop"));
        assert_eq!(main("Tool.kt", "package shop\n\ninternal object Tool {\n    @JvmStatic\n    fun main(args: Array<String>) {}\n}\n").as_deref(), Some("shop.Tool"));
        assert_eq!(main("App.kt", "class Other\nopen class App(val x: Int) {\n    companion object {\n        @JvmStatic fun main(args: Array<String>) {}\n    }\n}\n").as_deref(), Some("App"));
        assert_eq!(main("Both.kt", "object Tool {\n    @JvmStatic fun main(args: Array<String>) {}\n}\nfun main() {}\n").as_deref(), Some("BothKt"));
        for text in ["class Cart {\n    fun main() {}\n}", "private fun main() {}", "fun mainly() {}", "/*\n * fun main()\n */", ""] { assert_eq!(main("Cart.kt", text), None, "{text}") }
        assert_eq!(["internal data class Cart(val x: Int)", "enum class `A b` {", "val subclass = 1", "fun interface Run", "// class A", "class"].map(declared), [Some("Cart"), Some("A b"), None, Some("Run"), None, None]);
    }

    #[test]
    fn run_current_file_runs_a_kotlin_file_of_a_build() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "api/app/build.gradle.kts", "");
        let run = |file: &str, text: &str| open_file(d.path(), &d.path().join(file), text).map(|c| (c.name.clone(), c.cwd.clone(), c.kind.id, c.text("main_class").unwrap().to_owned()));
        let main = "package com.acme.shop\n\nfun main() {}\n";
        assert_eq!(run("api/app/src/main/kotlin/shop/Main.kt", main), Ok(("Kotlin: api/app/src/main/kotlin/shop/Main.kt".into(), Some("api/app".into()), "kotlin", "com.acme.shop.MainKt".into())));
        // One whose start does not show it all.
        assert_eq!(run("api/app/src/main/kotlin/Long.kt", &"// a line\n".repeat(7_000)).unwrap().3, "LongKt");
        for (file, text, why) in [("Main.kt", main, NO_BUILD), ("api/app/src/main/kotlin/Cart.kt", "class Cart\n", "This file has no main function"), ("api/app/src/test/kotlin/Help.kt", main, "This file holds tests: Run Tests in File runs them"),
            ("api/app/build.gradle.kts", "plugins {}", "Lenz does not run Kotlin scripts yet"), ("api/app/src/jvmMain/kotlin/Main.kt", main, "Lenz runs the Kotlin programs of src/main, and this file is of another source set")] {
            assert_eq!(run(file, text), Err(why), "{file}");
        }
    }

    const TESTS: &str = "package com.acme.shop\n\nclass CartTest {\n    @Test fun `adds two prices, both (of them)`() {}\n    @Test fun `Costs #1`() {}\n    @Test internal fun hidden() {}\n    @Nested inner class `When empty` {\n        @Test fun pays() {}\n    }\n}\nclass MoreTest {\n    @Test fun more() {}\n}\n";

    #[test]
    fn kotlin_tests_are_named_as_their_tool_takes_them() {
        let d = tempfile::tempdir().unwrap();
        for tool in ["m/pom.xml", "g/build.gradle.kts", "m/mvnw", "g/gradlew"] { put(d.path(), tool, "<project/>") }
        let tests = JUNIT.tests.unwrap();
        let last = |tool: &str, targets: &[(&str, Option<&str>)]| {
            let targets: Vec<Target> = targets.iter().map(|(file, name)| {
                let file = d.path().join(tool).join("src/test").join(file);
                Target { file, line: Some(1), framework: &JUNIT, selector: name.and_then(|n| (tests.named)(n)), lines: Vec::new() }
            }).collect();
            let plan = (tests.plan)(&targets, &d.path().join(tool), &Env::default()).unwrap();
            let args: Vec<String> = plan.args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
            args.iter().enumerate().filter(|(i, a)| a.starts_with("-Dtest=") || i.checked_sub(1).and_then(|i| args.get(i)).is_some_and(|a| a == "--tests")).map(|(_, a)| a.clone()).collect::<Vec<_>>()
        };
        for tool in ["m", "g"] { put(d.path(), &format!("{tool}/src/test/kotlin/shop/Carts.kt"), TESTS) }
        let failed: Vec<_> = ["CartTest.adds two prices, both (of them)", "CartTest.Costs #1", "CartTest.hidden", "CartTest.When empty.pays[2]", "CartTest.When empty"].map(|n| ("kotlin/shop/Carts.kt", Some(n))).into();
        assert_eq!(last("m", &failed), ["-Dtest=com.acme.shop.CartTest#adds two prices? both ?of them?+Costs ?1+hidden$*,com.acme.shop.CartTest$When empty#pays,com.acme.shop.CartTest$When empty,com.acme.shop.CartTest$When empty$*"]);
        assert_eq!(last("g", &failed), ["com.acme.shop.CartTest.adds two prices, both (of them)", "com.acme.shop.CartTest.Costs #1", "com.acme.shop.CartTest.hidden$*", "com.acme.shop.CartTest$When empty.pays", "com.acme.shop.CartTest$When empty", "com.acme.shop.CartTest$When empty$*"]);
        // A file runs all its classes; one without tests of its own, the class it is called.
        assert_eq!(last("g", &[("kotlin/shop/Carts.kt", None)]), ["com.acme.shop.CartTest", "com.acme.shop.CartTest$*", "com.acme.shop.MoreTest", "com.acme.shop.MoreTest$*"]);
        put(d.path(), "g/src/test/kotlin/shop/deep/ATest.kt", "package com.acme.shop.deep\nclass ATest : BaseTest()\n");
        put(d.path(), "g/src/test/kotlin/shop/deep/BTest.kt", "package com.acme.shop.deep\nclass BTest : BaseTest()\n");
        assert_eq!(last("g", &[("kotlin/shop/deep/ATest.kt", None)]), ["com.acme.shop.deep.ATest", "com.acme.shop.deep.ATest$*"]);
        // All the files of a folder: its package, also where the folders leave out its beginning.
        let both = [("kotlin/shop/deep/ATest.kt", None), ("kotlin/shop/deep/BTest.kt", None)];
        assert_eq!(last("g", &both), ["com.acme.shop.deep.*"]);
        put(d.path(), "g/src/test/kotlin/shop/deep/BTest.kt", "package com.other\nclass BTest\n");
        assert_eq!(last("g", &both), ["com.acme.shop.deep.ATest", "com.acme.shop.deep.ATest$*", "com.other.BTest", "com.other.BTest$*"]);
        // Java's tests of the same package are none of those asked for.
        for f in ["java/shop/A1Test.java", "java/shop/A2Test.java", "kotlin/shop/deep/BTest.kt"] { put(d.path(), &format!("g/src/test/{f}"), "package shop;\nclass A {}\n") }
        assert_eq!(last("g", &[("java/shop/A1Test.java", None), ("java/shop/A2Test.java", None)]), ["shop.A1Test", "shop.A1Test$*", "shop.A2Test", "shop.A2Test$*"]);
    }

    #[test]
    fn a_configurations_test_may_have_spaces_and_commas() {
        let d = tempfile::tempdir().unwrap();
        for f in ["build.gradle.kts", "gradlew"] { put(d.path(), f, "") }
        let last = |test: &str| {
            let c = parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"junit\"\ntest = \"{test}\"\n")).unwrap().configurations.remove(0);
            let plan = super::super::plan(&c, d.path(), &Env::default(), d.path()).unwrap();
            let args: Vec<String> = plan.args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
            args.iter().skip_while(|a| *a != "test").skip(1).filter(|a| *a != "--tests" && !a.ends_with("$*")).cloned().collect::<Vec<_>>()
        };
        assert_eq!(last("shop.CartTest#adds two prices, both #1, shop.CartTest$When empty#pays"), ["shop.CartTest.adds two prices, both #1", "shop.CartTest$When empty.pays"]);
        assert_eq!(last("shop.CartTest#a,CartTest#b shop.PriceTest"), ["shop.CartTest.a", "CartTest.b", "shop.PriceTest"]);
        assert_eq!(last("ATest BTest,CTest"), ["ATest", "BTest", "CTest"]);
        // Classes without their package, after a test and after a class inside another.
        assert_eq!(last("CartTest#a,PriceTest"), ["CartTest.a", "PriceTest"]);
        assert_eq!(last("CartTest#a PriceTest#b, OrderIT"), ["CartTest.a", "PriceTest.b", "OrderIT"]);
        assert_eq!(last("CartTest$Inner,PriceTest"), ["CartTest$Inner", "PriceTest"]);
        assert_eq!(last("CartTest#wrong, Really a Test, or Not"), ["CartTest.wrong, Really a Test, or Not"]);
    }

    /// Rerun Failed Tests names each test of a file by itself.
    #[test]
    fn many_tests_of_one_file_are_planned_at_once() {
        let d = tempfile::tempdir().unwrap();
        for f in ["build.gradle.kts", "gradlew"] { put(d.path(), f, "") }
        let body: String = (0..600).map(|i| format!("    @Test fun `adds {i} and more`() {{ assertEquals({i}, Cart(listOf({i})).total(), \"of {i}\") }}\n")).collect();
        put(d.path(), "src/test/kotlin/CartTest.kt", &format!("package shop\n\nclass CartTest {{\n{body}}}\n"));
        let targets: Vec<Target> = (0..600).map(|i| Target { selector: Some(Selector::Method(format!("CartTest.adds {i} and more"))), ..Target::whole(d.path().join("src/test/kotlin/CartTest.kt"), &JUNIT) }).collect();
        let began = std::time::Instant::now();
        let plan = (JUNIT.tests.unwrap().plan)(&targets, d.path(), &Env::default()).unwrap();
        assert_eq!(plan.args.iter().filter(|a| a.to_string_lossy().starts_with("shop.CartTest.adds ")).count(), 600);
        assert!(began.elapsed().as_secs() < 5, "one reading of the file, not one for each test: {:?}", began.elapsed());
    }

    fn proposed(root: &Path, rel: &str, text: &str) -> Option<NewTest> {
        (java::GROUP.new_test?.file()?.propose)(&Source { root, rel, text, files: &[], settings: &Settings::default() })
    }

    #[test]
    fn create_test_makes_a_kotlin_test_with_the_builds_own_library() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "k/build.gradle.kts", "dependencies { testImplementation(kotlin(\"test\")) }\ntasks.test { useJUnitPlatform() }");
        put(d.path(), "j/build.gradle.kts", "tasks.test { useJUnitPlatform() }");
        let source = "package com.acme.shop\n\nclass Cart\n";
        let made = |path: &str, imports: &str| Some((path.to_owned(), format!("package com.acme.shop\n\n{imports}\nclass CartTest {{\n    @Test\n    fun test() {{\n        |\n    }}\n}}\n")));
        let shown = |new: NewTest| (new.path, format!("{}|{}", &new.text[..new.caret], &new.text[new.caret..]));
        assert_eq!(proposed(d.path(), "k/src/main/kotlin/shop/Cart.kt", source).map(shown), made("k/src/test/kotlin/shop/CartTest.kt", "import kotlin.test.*\n"));
        assert_eq!(proposed(d.path(), "k/src/commonMain/kotlin/shop/cart.kt", source).map(shown), made("k/src/commonTest/kotlin/shop/CartTest.kt", "import kotlin.test.*\n"));
        assert_eq!(proposed(d.path(), "j/src/main/java/shop/Cart.kt", source).map(shown), made("j/src/test/java/shop/CartTest.kt", "import org.junit.jupiter.api.Assertions.*\nimport org.junit.jupiter.api.Test\n"));
        for rel in ["k/src/test/kotlin/shop/Cart.kt", "k/build.gradle.kts"] { assert!(proposed(d.path(), rel, source).is_none(), "{rel}") }
        // At another path: that file's class, and its folder in the package, whose beginning no folder has.
        let new = proposed(d.path(), "k/src/main/kotlin/shop/Cart.kt", source).unwrap();
        let placed = java::GROUP.new_test.unwrap().file().unwrap().placed.unwrap();
        let moved = shown(placed(NewTest { path: "k/src/test/kotlin/shop/deep/PriceTest.kt".into(), ..new }, "k/src/test/kotlin/shop/CartTest.kt"));
        assert!(moved.1.starts_with("package com.acme.shop.deep\n\n") && moved.1.contains("class PriceTest {\n    @Test\n    fun test() {\n        |\n"), "{moved:?}");
    }

    #[test]
    fn a_kotlin_build_offers_its_tests_and_its_spring_boot_application() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "build.gradle.kts", "plugins { id(\"org.springframework.boot\") }");
        put(d.path(), "src/main/kotlin/ShopApplication.kt", "package com.acme\n\n@SpringBootApplication\nclass ShopApplication\n\nfun main(args: Array<String>) {\n    runApplication<ShopApplication>(*args)\n}\n");
        put(d.path(), "src/test/kotlin/ShopTest.kt", "");
        let found: Vec<(String, Kind, String)> = find(d.path(), ["src/main/kotlin/ShopApplication.kt"], &Settings::default()).configurations.iter().map(|c| (c.name.clone(), c.kind, c.detail())).collect();
        assert_eq!(found, [("Spring Boot: ShopApplication".into(), &KOTLIN, "java com.acme.ShopApplicationKt".into()), ("JUnit".into(), &JUNIT, "all tests".into())]);
    }

    /// A build of each tool with Kotlin and Java in one module.
    pub(crate) fn shop(root: &Path) {
        const MAIN: &str = "package com.acme.shop\n\nclass Cart(val prices: List<Int>) {\n    fun total(): Int {\n        var sum = 0\n        prices.forEach { price ->\n            sum += price\n        }\n        return sum\n    }\n}\n\nfun fail() {\n    // It has none.\n    throw IllegalStateException(\"no cart\")\n}\n\nobject Tool {\n    @JvmStatic\n    fun main(args: Array<String>) = println(\"tool ${args.size}\")\n}\n\nfun main(args: Array<String>) {\n    val total = Cart(listOf(40, 2)).total()\n    println(Price.of(total) + \" \" + args.joinToString(\"|\"))\n}\n";
        const TESTS: &str = "package com.acme.shop

import kotlin.test.*
import org.junit.jupiter.api.Nested
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.ValueSource

class CartTest {
    @BeforeTest
    fun start() {}
    @Test
    fun `wrong, really`() = assertEquals(\"a\\nb\", \"a\\nc\", \"the text\")
    @Test
    fun `Breaks (1) #x`() = fail()
    @Test internal fun hidden() {}
    @Ignore @Test fun later() {}
    @ParameterizedTest @ValueSource(ints = [1, 2]) fun positive(n: Int) = assertTrue(n > 0)
    @Nested inner class `When empty` {
        @Test fun `costs nothing`() = assertEquals(0, Cart(emptyList()).total())
    }
}
internal class SecondTest {
    @Test fun runs() {}
}
";
        const POM: &str = "<project><modelVersion>4.0.0</modelVersion><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version><properties><kotlin.version>2.4.21</kotlin.version><maven.compiler.release>21</maven.compiler.release><kotlin.compiler.jvmTarget>21</kotlin.compiler.jvmTarget><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties><dependencyManagement><dependencies><dependency><groupId>org.junit</groupId><artifactId>junit-bom</artifactId><version>5.11.4</version><type>pom</type><scope>import</scope></dependency></dependencies></dependencyManagement><dependencies><dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.4.21</version></dependency><dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-test-junit5</artifactId><version>2.4.21</version><scope>test</scope></dependency><dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><scope>test</scope></dependency></dependencies><build><sourceDirectory>src/main/kotlin</sourceDirectory><testSourceDirectory>src/test/kotlin</testSourceDirectory><plugins><plugin><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-maven-plugin</artifactId><version>2.4.21</version><executions><execution><id>compile</id><phase>process-sources</phase><goals><goal>compile</goal></goals><configuration><sourceDirs><sourceDir>src/main/kotlin</sourceDir><sourceDir>src/main/java</sourceDir></sourceDirs></configuration></execution><execution><id>test-compile</id><phase>process-test-sources</phase><goals><goal>test-compile</goal></goals></execution></executions></plugin><plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution><id>java-compile</id><phase>compile</phase><goals><goal>compile</goal></goals><configuration><compileSourceRoots><r>src/main/java</r></compileSourceRoots></configuration></execution></executions></plugin><plugin><artifactId>maven-surefire-plugin</artifactId><version>3.5.2</version></plugin></plugins></build></project>";
        for tool in ["m", "g"] {
            put(root, &format!("{tool}/src/main/kotlin/shop/Main.kt"), MAIN);
            put(root, &format!("{tool}/src/main/java/com/acme/shop/Price.java"), "package com.acme.shop;\n\npublic class Price {\n    public static String of(int total) {\n        return total + \" euro\";\n    }\n}\n");
            put(root, &format!("{tool}/src/test/kotlin/CartTests.kt"), TESTS);
        }
        put(root, "m/pom.xml", POM);
        put(root, "g/settings.gradle.kts", "rootProject.name = \"shop\"\n");
        put(root, "g/build.gradle.kts", "plugins { kotlin(\"jvm\") version \"2.4.21\" }\nrepositories { mavenCentral() }\ndependencies {\n    testImplementation(kotlin(\"test\"))\n    testImplementation(\"org.junit.jupiter:junit-jupiter:5.11.4\")\n    testRuntimeOnly(\"org.junit.platform:junit-platform-launcher\")\n}\ntasks.test { useJUnitPlatform() }\n");
    }

    /// `LENZ_JAVA_TESTS=1` with `java`, `mvn` and `gradle` on `PATH`.
    #[test]
    fn the_installed_tools_build_and_run_a_kotlin_program() {
        if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
        let d = tempfile::tempdir().unwrap();
        let root = &d.path().canonicalize().unwrap();
        shop(root);
        for tool in ["m", "g"] {
            let file = root.join(tool).join("src/main/kotlin/shop/Main.kt");
            let mut c = open_file(root, &file, &std::fs::read_to_string(&file).unwrap()).unwrap();
            c.args = vec!["it's".into(), "$HOME".into()];
            let tried = |main: &str| {
                let c = c.clone().with("main_class", Value::Text(main.into()));
                let p = super::super::plan(&c, root, &Env::default(), &root.join("cache")).unwrap();
                let out = std::process::Command::new(&p.program).args(&p.args).current_dir(&p.cwd).output().unwrap();
                (String::from_utf8_lossy(&out.stdout).trim().to_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
            };
            let main = "com.acme.shop.MainKt";
            let (out, err) = tried(main);
            assert_eq!(out, "42 euro it's|$HOME", "{tool}: {err}");
            assert_eq!(tried("com.acme.shop.Tool").0, "tool 2", "{tool}");
        }
        // A test that Create Test makes.
        for tool in ["m", "g"] {
            let rel = format!("{tool}/src/main/kotlin/shop/Main.kt");
            let new = proposed(root, &rel, "package com.acme.shop\n").unwrap();
            put(root, &new.path, &new.text);
            let p = (JUNIT.tests.unwrap().plan)(&[Target::whole(root.join(&new.path), &JUNIT)], &root.join(tool), &Env::default()).unwrap();
            let out = std::process::Command::new(&p.program).args(&p.args).current_dir(&p.cwd).output().unwrap();
            assert!(out.status.success(), "{tool}: {}", String::from_utf8_lossy(&out.stdout));
        }
    }
}
