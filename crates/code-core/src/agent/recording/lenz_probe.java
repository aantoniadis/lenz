// Lenz's Recording probe helper for Java and Kotlin (JDK 17 or later). Lenz runs it with the JDK's source launcher:
//   java lenz_probe.java <maven|gradle|javac> <driver.java>
// It builds the project into LENZ_PROBE_WORK (never into the project), runs the driver on the project's classpath
// under the JVM's debugger, and records the steps listed in LENZ_PROBE_STEPS (tab-separated: path, line, name) while
// the driver's record(...) method is on the stack: a breakpoint at each step, stepped over and read in the same frame
// once that frame is on another line, or as the line left it when the frame returned. A function's own line reads
// its parameters as the call starts. Values are written as JSON lines to LENZ_PROBE_FILE; a line that runs again is
// another hit. A name is a local, a field of this, a static field, or a dotted path of fields; a value shows as its
// toString() when its class overrides it (with breakpoints off meanwhile), else as its fields. Classes need their
// local variable tables (javac -g, which Lenz's own javac call, Maven's and Gradle's defaults and Kotlin all give).
// The build's time is written to LENZ_PROBE_WORK/build-seconds. Lenz removes the work folder with the Recording.
import com.sun.jdi.*;
import com.sun.jdi.connect.Connector;
import com.sun.jdi.connect.ListeningConnector;
import com.sun.jdi.event.*;
import com.sun.jdi.request.*;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.stream.*;
import javax.tools.ToolProvider;

public class LenzProbe {
    static final int MAX_TEXT = 500, MAX_HITS = 5000, MAX_ITEMS = 20;

    record Step(String file, int line, List<String> names) {}
    record Pending(Step step, ThreadReference thread, int depth, Method method, Map<String, String> before) {}

    static final Map<EventRequest, Step> moved = new HashMap<>(), byRequest = new HashMap<>();
    static final List<Pending> pending = new ArrayList<>();
    static final Map<String, Integer> hits = new HashMap<>();
    static List<Step> steps;
    static Writer out;
    static int written;
    static String driverName;
    static EventRequestManager requests;

    public static void main(String[] args) throws Exception {
        if (args.length != 2) { System.err.println("usage: LenzProbe <maven|gradle|javac> <driver.java>"); System.exit(2); }
        Path root = Path.of("").toAbsolutePath(), driver = Path.of(args[1]).toAbsolutePath();
        Path work = Path.of(env("LENZ_PROBE_WORK")).toAbsolutePath();
        Files.createDirectories(work);
        steps = readSteps(Path.of(env("LENZ_PROBE_STEPS")));
        long started = System.nanoTime();
        String classpath = switch (args[0]) {
            case "maven" -> maven(root, work);
            case "gradle" -> gradle(root, work);
            case "javac" -> javac(root, work);
            default -> throw new IllegalArgumentException("unknown build " + args[0]);
        };
        double seconds = (System.nanoTime() - started) / 1e9;
        Files.writeString(work.resolve("build-seconds"), String.format(Locale.ROOT, "%.1f", seconds));
        System.err.printf(Locale.ROOT, "lenz: built in %.1fs%n", seconds);
        out = Files.newBufferedWriter(Path.of(env("LENZ_PROBE_FILE")), StandardCharsets.UTF_8, StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        driverName = driver.getFileName().toString();
        System.exit(run(classpath, driver));
    }

    static String env(String name) {
        String value = System.getenv(name);
        if (value == null || value.isEmpty()) { System.err.println("lenz: " + name + " is not set"); System.exit(2); }
        return value;
    }

    static List<Step> readSteps(Path file) throws IOException {
        Map<String, Step> byPlace = new LinkedHashMap<>();
        for (String line : Files.readAllLines(file)) {
            String[] f = line.split("\t", -1);
            if (f.length != 3 || !f[2].matches("[A-Za-z_$][\\w$]*(\\.[A-Za-z_$][\\w$]*)*")) continue;
            int n;
            try { n = Integer.parseInt(f[1]); } catch (NumberFormatException e) { continue; }
            byPlace.computeIfAbsent(f[0] + ":" + n, k -> new Step(f[0], n, new ArrayList<>())).names().add(f[2]);
        }
        return new ArrayList<>(byPlace.values());
    }

    // ---- Builds -------------------------------------------------------------------------------------------------

    static void exec(Path dir, List<String> command) throws IOException, InterruptedException {
        System.err.println("lenz: " + String.join(" ", command));
        int code = new ProcessBuilder(command).directory(dir.toFile()).inheritIO().start().waitFor();
        if (code != 0) { System.err.println("lenz: the build failed (exit " + code + ")"); System.exit(code); }
    }

    static String tool(Path root, String wrapper, String program) {
        Path w = root.resolve(wrapper);
        return Files.isExecutable(w) ? w.toString() : program;
    }

    /** Maven resolves the dependencies; javac compiles src/main/java into the work folder. */
    static String maven(Path root, Path work) throws Exception {
        Path deps = work.resolve("dependencies.txt");
        exec(root, List.of(tool(root, "mvnw", "mvn"), "-q", "-B", "dependency:build-classpath", "-Dmdep.outputFile=" + deps));
        String cp = Files.exists(deps) ? Files.readString(deps).trim() : "";
        Path sources = root.resolve("src/main/java");
        Path classes = compile(Files.isDirectory(sources) ? sources : root, cp, work);
        return join(classes.toString(), dir(root.resolve("src/main/resources")), cp);
    }

    /** Gradle compiles into the work folder (an init script moves every project's build folder there) and prints the
     *  runtime classpath of every project that has one. */
    static String gradle(Path root, Path work) throws Exception {
        Path init = work.resolve("lenz-init.gradle"), cp = work.resolve("classpath");
        Files.createDirectories(cp);
        Files.writeString(init, """
            def lenzWork = new File(System.getenv('LENZ_PROBE_WORK'))
            allprojects { p ->
                p.layout.buildDirectory.set(new File(lenzWork, 'build/' + (p.path == ':' ? 'root' : p.path.substring(1).replace(':', '/'))))
                p.plugins.withId('java') {
                    p.tasks.register('lenzClasspath') {
                        dependsOn 'classes'
                        def files = p.sourceSets.main.runtimeClasspath
                        def target = new File(lenzWork, 'classpath/' + (p.path == ':' ? 'root' : p.path.substring(1).replace(':', '_')) + '.txt')
                        doLast { target.text = files.asPath }
                    }
                }
            }
            """);
        exec(root, List.of(tool(root, "gradlew", "gradle"), "-q", "--no-daemon", "--no-configuration-cache", "--init-script", init.toString(),
            "--project-cache-dir", work.resolve("gradle").toString(), "-Pkotlin.project.persistent.dir=" + work.resolve("kotlin"),
            "-Pkotlin.compiler.execution.strategy=in-process", "lenzClasspath"));
        Set<String> entries = new LinkedHashSet<>();
        try (Stream<Path> files = Files.list(cp)) {
            for (Path f : files.sorted().toList()) entries.addAll(Arrays.asList(Files.readString(f).trim().split(File.pathSeparator)));
        }
        entries.remove("");
        return String.join(File.pathSeparator, entries);
    }

    /** No build tool: javac compiles every .java file under the project, with the jars in lib/. */
    static String javac(Path root, Path work) throws Exception {
        String jars = "";
        Path lib = root.resolve("lib");
        if (Files.isDirectory(lib)) try (Stream<Path> s = Files.list(lib)) {
            jars = s.filter(p -> p.toString().endsWith(".jar")).map(Path::toString).sorted().collect(Collectors.joining(File.pathSeparator));
        }
        return join(compile(root, jars, work).toString(), jars);
    }

    static final Set<String> SKIPPED = Set.of("target", "build", "out", "node_modules", "bin");

    static Path compile(Path sources, String classpath, Path work) throws IOException {
        List<String> files;
        try (Stream<Path> s = Files.walk(sources)) {
            // Not in hidden folders or other builds' output.
            files = s.filter(p -> p.toString().endsWith(".java"))
                .filter(p -> { for (Path part : sources.relativize(p)) if (part.toString().startsWith(".") || SKIPPED.contains(part.toString())) return false; return true; })
                .map(Path::toString).sorted().toList();
        }
        Path classes = work.resolve("classes");
        Files.createDirectories(classes);
        if (files.isEmpty()) return classes;
        List<String> options = new ArrayList<>(List.of("-g", "-parameters", "-nowarn", "-d", classes.toString(), "-cp", classpath));
        options.addAll(files);
        System.err.println("lenz: javac " + files.size() + " file" + (files.size() == 1 ? "" : "s"));
        var javac = ToolProvider.getSystemJavaCompiler();
        if (javac == null || javac.run(null, null, null, options.toArray(String[]::new)) != 0) {
            System.err.println("lenz: the build failed");
            System.exit(1);
        }
        return classes;
    }

    static String dir(Path p) { return Files.isDirectory(p) ? p.toString() : ""; }

    static String join(String... parts) { return Arrays.stream(parts).filter(s -> !s.isEmpty()).collect(Collectors.joining(File.pathSeparator)); }

    // ---- The run ------------------------------------------------------------------------------------------------

    static int run(String classpath, Path driver) throws Exception {
        ListeningConnector listen = Bootstrap.virtualMachineManager().listeningConnectors().stream()
            .filter(c -> c.name().equals("com.sun.jdi.SocketListen")).findFirst().orElseThrow();
        Map<String, Connector.Argument> arguments = listen.defaultArguments();
        arguments.get("port").setValue("0");
        arguments.get("localAddress").setValue("127.0.0.1");
        String address = listen.startListening(arguments);
        String java = Path.of(System.getProperty("java.home"), "bin", "java").toString();
        Process process = new ProcessBuilder(java, "-agentlib:jdwp=transport=dt_socket,server=n,suspend=y,address=" + address,
            "-cp", classpath, driver.toString()).inheritIO().start();
        VirtualMachine vm = listen.accept(arguments);
        listen.stopListening(arguments);
        requests = vm.eventRequestManager();
        Set<String> names = new HashSet<>();
        for (Step s : steps) names.add(Path.of(s.file()).getFileName().toString());
        for (String name : names) {
            ClassPrepareRequest r = requests.createClassPrepareRequest();
            r.addSourceNameFilter(name);
            r.setSuspendPolicy(EventRequest.SUSPEND_EVENT_THREAD);
            r.enable();
        }
        for (ReferenceType t : vm.allClasses()) install(t);
        vm.resume();
        try {
            loop(vm.eventQueue());
        } catch (VMDisconnectedException e) {
            // The program ended.
        }
        out.close();
        return process.waitFor();
    }

    static void loop(EventQueue queue) throws Exception {
        while (true) {
            EventSet set = queue.remove();
            List<Event> events = new ArrayList<>();
            set.forEach(events::add);
            // Steps first: a pending line is read before a breakpoint at the same place adds another.
            events.sort(Comparator.comparingInt(e -> e instanceof StepEvent ? 0 : 1));
            ThreadReference stepped = null;
            for (Event e : events) {
                if (e instanceof VMDeathEvent || e instanceof VMDisconnectEvent) return;
                if (e instanceof ClassPrepareEvent cp) install(cp.referenceType());
                else if (e instanceof StepEvent s) { onStep(s); stepped = s.thread(); }
                else if (e instanceof BreakpointEvent b) { onBreak(b); stepped = b.thread(); }
            }
            if (stepped != null) step(stepped);
            out.flush();
            set.resume();
        }
    }

    /** Breakpoints for the steps in this class: at a line's first place in each method, or, for a line with no code of
     *  its own (a method's declaration), at the start of the method declared there, marked as moved. */
    static void install(ReferenceType type) {
        List<String> paths;
        try { paths = type.sourcePaths(null); } catch (AbsentInformationException e) { return; }
        for (Step step : steps) {
            String file = step.file().replace('\\', '/');
            if (paths.stream().noneMatch(p -> file.endsWith("/" + p.replace('\\', '/')) || file.equals(p))) continue;
            try {
                List<Location> at = type.locationsOfLine(step.line());
                Set<Method> seen = new HashSet<>();
                for (Location l : at) if (seen.add(l.method())) breakpoint(l, step, byRequest);
                if (at.isEmpty()) {
                    Method declared = declaredAt(type, step.line());
                    if (declared != null) breakpoint(declared.location(), step, moved);
                }
            } catch (AbsentInformationException e) {
                // Compiled without line numbers.
            }
        }
    }

    static Method declaredAt(ReferenceType type, int line) throws AbsentInformationException {
        Method best = null;
        int bestLine = Integer.MAX_VALUE;
        for (Method m : type.methods()) {
            List<Location> lines = m.allLineLocations();
            if (lines.isEmpty()) continue;
            int first = lines.stream().mapToInt(Location::lineNumber).min().orElseThrow();
            int last = lines.stream().mapToInt(Location::lineNumber).max().orElseThrow();
            if (first <= line && line <= last) return null; // a line inside a method with no code: nothing to read
            if (first > line && first - line <= 10 && first < bestLine) { best = m; bestLine = first; }
        }
        return best;
    }

    static void breakpoint(Location at, Step step, Map<EventRequest, Step> into) {
        BreakpointRequest r = requests.createBreakpointRequest(at);
        r.setSuspendPolicy(EventRequest.SUSPEND_EVENT_THREAD);
        r.enable();
        into.put(r, step);
    }

    /** Whether the driver's record(...) is on this thread's stack. */
    static boolean recording(ThreadReference thread) throws IncompatibleThreadStateException {
        for (StackFrame f : thread.frames()) {
            Location l = f.location();
            try {
                if (l.method().name().equals("record") && l.sourceName().equals(driverName)) return true;
            } catch (AbsentInformationException e) {
                // A frame without a source name.
            }
        }
        return false;
    }

    static void onBreak(BreakpointEvent b) throws Exception {
        ThreadReference thread = b.thread();
        Step step = moved.get(b.request());
        if (step != null) {
            if (recording(thread)) write(step, read(step, thread.frame(0)));
            return;
        }
        step = byRequest.get(b.request());
        if (step == null || !recording(thread)) return;
        StackFrame top = thread.frame(0);
        pending.add(new Pending(step, thread, thread.frameCount(), b.location().method(), read(step, top)));
    }

    static void onStep(StepEvent s) throws Exception {
        ThreadReference thread = s.thread();
        int depth = thread.frameCount();
        Location at = s.location();
        for (int i = pending.size() - 1; i >= 0; i--) {
            Pending p = pending.get(i);
            if (!p.thread().equals(thread)) continue;
            if (depth < p.depth()) { pending.remove(i); write(p.step(), p.before()); }
            else if (depth == p.depth() && at.method().equals(p.method()) && at.lineNumber() != p.step().line()) {
                pending.remove(i);
                // A name that went out of scope with its line (a for loop's variable) keeps its value from before.
                Map<String, String> after = new LinkedHashMap<>(p.before());
                after.putAll(read(p.step(), thread.frame(0)));
                write(p.step(), after);
            }
        }
    }

    /** Steps over the current line of this thread while one of its steps is pending, from its current frame. */
    static void step(ThreadReference thread) {
        for (StepRequest r : new ArrayList<>(requests.stepRequests())) if (r.thread().equals(thread)) requests.deleteEventRequest(r);
        if (pending.stream().noneMatch(p -> p.thread().equals(thread))) return;
        StepRequest r = requests.createStepRequest(thread, StepRequest.STEP_LINE, StepRequest.STEP_OVER);
        for (String excluded : List.of("java.*", "javax.*", "jdk.*", "sun.*", "com.sun.*", "kotlin.*", "kotlinx.*")) r.addClassExclusionFilter(excluded);
        r.setSuspendPolicy(EventRequest.SUSPEND_EVENT_THREAD);
        r.enable();
    }

    // ---- Values -------------------------------------------------------------------------------------------------

    static Map<String, String> read(Step step, StackFrame frame) {
        Map<String, String> values = new LinkedHashMap<>();
        for (String name : step.names()) {
            try {
                Optional<Value> v = lookup(frame, name);
                if (v != null) values.put(name, text(v.orElse(null), frame.thread()));
            } catch (Exception e) {
                // Not readable here.
            }
        }
        return values;
    }

    /** The value of a name in a frame, or null when it has none there (Optional.empty() for a null value). */
    static Optional<Value> lookup(StackFrame frame, String name) throws Exception {
        String[] parts = name.split("\\.");
        Value v;
        ObjectReference self = frame.thisObject();
        if (parts[0].equals("this")) v = self;
        else {
            LocalVariable local = null;
            try { local = frame.visibleVariableByName(parts[0]); } catch (AbsentInformationException e) { /* no local names */ }
            if (local != null) v = frame.getValue(local);
            else if (self != null && self.referenceType().fieldByName(parts[0]) != null) v = self.getValue(self.referenceType().fieldByName(parts[0]));
            else {
                ReferenceType type = frame.location().declaringType();
                Field f = type.fieldByName(parts[0]);
                if (f == null || !f.isStatic()) return null;
                v = type.getValue(f);
            }
        }
        for (int i = 1; i < parts.length; i++) {
            if (!(v instanceof ObjectReference o) || v instanceof ArrayReference) return null;
            Field f = o.referenceType().fieldByName(parts[i]);
            if (f == null) return null;
            v = f.isStatic() ? o.referenceType().getValue(f) : o.getValue(f);
        }
        return Optional.ofNullable(v);
    }

    static final Set<String> BOXES = Set.of("java.lang.Integer", "java.lang.Long", "java.lang.Short", "java.lang.Byte", "java.lang.Double",
        "java.lang.Float", "java.lang.Boolean", "java.lang.Character");

    static String text(Value v, ThreadReference thread) {
        String s = text(v, thread, 0);
        return s.length() > MAX_TEXT ? s.substring(0, MAX_TEXT) + "…" : s;
    }

    static String text(Value v, ThreadReference thread, int depth) {
        if (v == null) return "null";
        if (v instanceof StringReference s) return quote(s.value());
        if (v instanceof CharValue c) return "'" + c.value() + "'";
        if (v instanceof PrimitiveValue p) return p.toString();
        if (v instanceof ArrayReference a) {
            List<String> items = new ArrayList<>();
            for (Value item : a.getValues(0, Math.min(a.length(), MAX_ITEMS))) items.add(text(item, thread, depth + 1));
            if (a.length() > MAX_ITEMS) items.add("…");
            return "[" + String.join(", ", items) + "]";
        }
        ObjectReference o = (ObjectReference) v;
        ReferenceType type = o.referenceType();
        if (BOXES.contains(type.name())) return text(o.getValue(type.fieldByName("value")), thread, depth);
        if (type instanceof ClassType c && c.superclass() != null && c.superclass().name().equals("java.lang.Enum")) {
            return ((StringReference) o.getValue(c.fieldByName("name"))).value();
        }
        if (type instanceof ClassType c) {
            Method toString = c.concreteMethodByName("toString", "()Ljava/lang/String;");
            if (toString != null && !toString.declaringType().name().equals("java.lang.Object")) {
                String shown = invoke(o, c, toString, thread);
                if (shown != null) return shown;
            }
        }
        if (depth > 1) return simple(type.name()) + "{…}";
        List<String> fields = new ArrayList<>();
        for (Field f : type.allFields()) {
            if (f.isStatic() || f.isSynthetic()) continue;
            if (fields.size() == MAX_ITEMS) { fields.add("…"); break; }
            fields.add(f.name() + "=" + text(o.getValue(f), thread, depth + 1));
        }
        return simple(type.name()) + "{" + String.join(", ", fields) + "}";
    }

    /** toString() in the program, with every breakpoint, step and class watch off meanwhile, so it cannot stop. */
    static String invoke(ObjectReference o, ClassType type, Method toString, ThreadReference thread) {
        List<EventRequest> on = new ArrayList<>();
        on.addAll(requests.breakpointRequests());
        on.addAll(requests.stepRequests());
        on.addAll(requests.classPrepareRequests());
        on.removeIf(r -> !r.isEnabled());
        on.forEach(EventRequest::disable);
        try {
            Value s = o.invokeMethod(thread, toString, List.of(), ObjectReference.INVOKE_SINGLE_THREADED);
            return s instanceof StringReference str ? str.value() : "null";
        } catch (Exception e) {
            return null;
        } finally {
            on.forEach(EventRequest::enable);
        }
    }

    static String simple(String name) { return name.substring(name.lastIndexOf('.') + 1); }

    static String quote(String s) {
        StringBuilder b = new StringBuilder("\"");
        for (char c : s.toCharArray()) {
            switch (c) {
                case '"' -> b.append("\\\"");
                case '\\' -> b.append("\\\\");
                case '\n' -> b.append("\\n");
                case '\t' -> b.append("\\t");
                case '\r' -> b.append("\\r");
                default -> b.append(c);
            }
        }
        return b.append('"').toString();
    }

    static void write(Step step, Map<String, String> values) throws IOException {
        for (var e : values.entrySet()) {
            String key = step.file() + ":" + step.line() + " " + e.getKey();
            int hit = hits.merge(key, 1, Integer::sum);
            if (++written > MAX_HITS) continue;
            out.write("{\"anchor\":" + json(step.file() + ":" + step.line()) + ",\"name\":" + json(e.getKey()) + ",\"value\":" + json(e.getValue())
                + ",\"hit\":" + hit + "}\n");
        }
    }

    static String json(String s) {
        StringBuilder b = new StringBuilder("\"");
        for (char c : s.toCharArray()) {
            if (c == '"' || c == '\\') b.append('\\').append(c);
            else if (c < 0x20) b.append(String.format("\\u%04x", (int) c));
            else b.append(c);
        }
        return b.append('"').toString();
    }
}
