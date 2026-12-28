package com.microsoft.java.debug.plugin.internal;

import com.microsoft.java.debug.core.DebugException;
import com.microsoft.java.debug.core.DebugSettings;
import com.microsoft.java.debug.core.IEvaluatableBreakpoint;
import com.microsoft.java.debug.core.JavaBreakpointLocation;
import com.microsoft.java.debug.core.adapter.AdapterUtils;
import com.microsoft.java.debug.core.adapter.Constants;
import com.microsoft.java.debug.core.adapter.ICompletionsProvider;
import com.microsoft.java.debug.core.adapter.IDebugAdapterContext;
import com.microsoft.java.debug.core.adapter.IEvaluationProvider;
import com.microsoft.java.debug.core.adapter.IHotCodeReplaceProvider;
import com.microsoft.java.debug.core.adapter.IProviderContext;
import com.microsoft.java.debug.core.adapter.ISourceLookUpProvider;
import com.microsoft.java.debug.core.adapter.IVirtualMachineManagerProvider;
import com.microsoft.java.debug.core.adapter.ProtocolServer;
import com.microsoft.java.debug.core.adapter.ProviderContext;
import com.microsoft.java.debug.core.protocol.Types;
import com.microsoft.java.debug.core.protocol.Types.SourceBreakpoint;
import com.microsoft.java.debug.plugin.internal.eval.JdtEvaluationProvider;
import com.sun.jdi.IncompatibleThreadStateException;
import com.sun.jdi.ObjectCollectedException;
import com.sun.jdi.ObjectReference;
import com.sun.jdi.ThreadReference;
import com.sun.jdi.Value;
import com.sun.jdi.VirtualMachine;
import com.sun.jdi.VirtualMachineManager;
import com.sun.jdi.connect.AttachingConnector;
import com.sun.jdi.connect.Connector;
import com.sun.jdi.connect.spi.Connection;
import java.io.BufferedInputStream;
import java.io.Closeable;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.io.UncheckedIOException;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.URI;
import java.net.URISyntaxException;
import java.net.UnixDomainSocketAddress;
import java.nio.ByteBuffer;
import java.nio.channels.SocketChannel;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.UnaryOperator;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.eclipse.core.resources.IProject;
import org.eclipse.core.resources.IResource;
import org.eclipse.core.resources.ResourcesPlugin;
import org.eclipse.core.runtime.IPath;
import org.eclipse.core.runtime.IProgressMonitor;
import org.eclipse.jdt.core.IJavaProject;
import org.eclipse.jdt.core.IOrdinaryClassFile;
import org.eclipse.jdt.core.JavaModelException;
import org.eclipse.jdt.ls.core.internal.IDelegateCommandHandler;
import org.eclipse.jdt.ls.core.internal.ProjectUtils;

/** One debug session of java-debug over Lenz's private socket, for the one program that connects to the port it returns. */
public class LenzDebug implements IDelegateCommandHandler {
    @Override
    public Object executeCommand(String id, List<Object> arguments, IProgressMonitor monitor) throws Exception {
        // Spring's devtools end the first main thread with an exception that nobody catches, and start another.
        DebugSettings.getCurrent().exceptionFilters.skipClasses = new String[] {"org.springframework.boot.devtools.restart.SilentExitExceptionHandler"};
        // A class without its source is shown decompiled: lines are those of that text.
        DebugSettings.getCurrent().debugSupportOnDecompiledSource = DebugSettings.Switch.ON;
        SocketChannel lenz = SocketChannel.open(UnixDomainSocketAddress.of((String) arguments.get(0)));
        ServerSocket listener = new ServerSocket(0, 1, InetAddress.getLoopbackAddress());
        PipedOutputStream asked = new PipedOutputStream();
        InputStream in = new PipedInputStream(asked, 1 << 16);
        OutputStream out = new OutputStream() {
            @Override public void write(int b) throws IOException { write(new byte[] {(byte) b}, 0, 1); }
            @Override public void write(byte[] b, int at, int n) throws IOException {
                ByteBuffer rest = ByteBuffer.wrap(b, at, n);
                while (rest.hasRemaining()) lenz.write(rest);
            }
        };
        Program program = new Program(listener);
        URI at = URI.create((String) arguments.get(1));
        String project = project(at);
        Projects projects = new Projects(project, at);
        Evaluations evaluations = new Evaluations(projects);
        start("Lenz debug requests", () -> {
            // They close from the last to the first. The end of its debugger would let a program that is held run on.
            try (lenz; asked; listener; program; Closeable end = () -> { if (evaluations.held()) program.exit(); }) {
                ByteBuffer read = ByteBuffer.allocate(1 << 14);
                while (lenz.read(read) >= 0) {
                    asked.write(read.array(), 0, read.position());
                    asked.flush();
                    read.clear();
                }
            } catch (IOException e) { /* Lenz is gone, and the session with it. */ }
        });
        start("Lenz debug session", () -> {
            try {
                IProviderContext context = new ProviderContext();
                context.registerProvider(ISourceLookUpProvider.class, new Sources(projects));
                context.registerProvider(IVirtualMachineManagerProvider.class, new Machines(program));
                context.registerProvider(IHotCodeReplaceProvider.class, new JavaHotCodeReplaceProvider());
                context.registerProvider(IEvaluationProvider.class, evaluations);
                context.registerProvider(ICompletionsProvider.class, new CompletionsProvider());
                new ProtocolServer(in, out, context).run();
            } catch (Throwable e) {
                org.eclipse.jdt.ls.core.internal.JavaLanguageServerPlugin.logException("Lenz's debug session", e);
            }
        });
        return Map.of("port", listener.getLocalPort(), "project", project);
    }

    /** The innermost Java project that holds the file or folder `at`; empty for none. */
    private static String project(URI at) {
        return Arrays.stream(ResourcesPlugin.getWorkspace().getRoot().findContainersForLocationURI(at)).map(IResource::getProject)
            .filter(ProjectUtils::isJavaProject).max(Comparator.comparingInt(p -> p.getLocation().segmentCount())).map(IProject::getName).orElse("");
    }

    private static void start(String name, Runnable run) {
        Thread thread = new Thread(run, name);
        thread.setDaemon(true);
        thread.start();
    }

    /** The build's Java projects: the one named `own`, then those below the folder `at`, then the others. */
    private static class Projects {
        private final List<IJavaProject> all;
        private final Map<String, IJavaProject> of = new ConcurrentHashMap<>();

        Projects(String own, URI at) {
            IPath below = IPath.fromOSString(Path.of(at).toString());
            all = Arrays.stream(ProjectUtils.getJavaProjects()).filter(p -> p.getProject().getLocation() != null)
                .sorted(Comparator.comparingInt(p -> p.getElementName().equals(own) ? 0 : below.isPrefixOf(p.getProject().getLocation()) ? 1 : 2)).toList();
        }

        /** The first that knows the class `type` or the one around it, or the first of all; null where there is none. */
        IJavaProject of(String type) {
            // A name may begin with `$`.
            int inner = type.indexOf('$', type.lastIndexOf('.') + 2);
            String outer = inner < 0 ? type : type.substring(0, inner);
            return all.isEmpty() ? null : of.computeIfAbsent(outer, name -> all.stream().filter(p -> {
                try { return p.findType(name) != null; } catch (JavaModelException e) { return false; }
            }).findFirst().orElse(all.get(0)));
        }
    }

    /** Evaluates as the project of the code that is stopped: java-debug knows one for all, and at the top of a build none. */
    private static class Evaluations implements IEvaluationProvider {
        private final Projects projects;
        private final Map<String, JdtEvaluationProvider> each = new ConcurrentHashMap<>();
        private volatile IDebugAdapterContext context;

        Evaluations(Projects projects) { this.projects = projects; }

        /** Whether a thread of the program is stopped, as it is before java-debug knows it, or cannot be asked. */
        boolean held() {
            try {
                return context == null || context.getThreadCache().visibleThreads(context).stream().anyMatch(t -> {
                    try { return t.isSuspended(); } catch (ObjectCollectedException e) { return false; }
                });
            } catch (RuntimeException e) { return true; }
        }

        private JdtEvaluationProvider in(String type) {
            IJavaProject project = projects.of(type);
            return each.computeIfAbsent(project == null ? "" : project.getElementName(), name -> {
                JdtEvaluationProvider one = new JdtEvaluationProvider();
                one.initialize(context, Map.of(Constants.PROJECT_NAME, name));
                return one;
            });
        }

        private JdtEvaluationProvider at(ThreadReference thread, int depth) {
            try { return in(thread.frame(depth).location().declaringType().name()); }
            catch (IncompatibleThreadStateException | IndexOutOfBoundsException e) { return in(""); }
        }

        @Override public void initialize(IDebugAdapterContext context, Map<String, Object> options) { this.context = context; }
        @Override public boolean isInEvaluation(ThreadReference thread) { return each.values().stream().anyMatch(e -> e.isInEvaluation(thread)); }
        @Override public CompletableFuture<Value> evaluate(String text, ThreadReference thread, int depth) { return at(thread, depth).evaluate(text, thread, depth); }
        @Override public CompletableFuture<Value> evaluate(String text, ObjectReference self, ThreadReference thread) { return in(self.referenceType().name()).evaluate(text, self, thread); }
        @Override public CompletableFuture<Value> evaluateForBreakpoint(IEvaluatableBreakpoint breakpoint, ThreadReference thread) { return at(thread, 0).evaluateForBreakpoint(breakpoint, thread); }
        @Override public CompletableFuture<Value> invokeMethod(ObjectReference self, String name, String signature, Value[] arguments, ThreadReference thread, boolean ofSuper) {
            return in(self.referenceType().name()).invokeMethod(self, name, signature, arguments, thread, ofSuper);
        }
        @Override public void clearState(ThreadReference thread) { each.values().forEach(e -> e.clearState(thread)); }
    }

    /**
     * java-debug finds none of Java's own classes in a JDK that came without their sources, as Linux packages it, and knows no
     * Kotlin: which class a line of it is in, and where its files are.
     */
    private static class Sources extends JdtSourceLookUpProvider {
        private final Projects projects;

        private final Kotlin kotlin;

        Sources(Projects projects) { this.projects = projects; this.kotlin = new Kotlin(projects); }

        @Override public JavaBreakpointLocation[] getBreakpointLocations(String uri, SourceBreakpoint[] points) throws DebugException {
            String path = uri == null || !uri.endsWith(".kt") ? null : AdapterUtils.toPath(uri);
            if (path == null) return super.getBreakpointLocations(uri, points);
            Kotlin.Source source = Kotlin.Source.of(Path.of(path));
            return Arrays.stream(points).map(point -> {
                JavaBreakpointLocation at = new JavaBreakpointLocation(point.line, point.column);
                at.setClassName(source.at(point.line));
                at.setAvailableBreakpointLocations(new Types.BreakpointLocation[] {new Types.BreakpointLocation(point.line, 0)});
                return at;
            }).toArray(JavaBreakpointLocation[]::new);
        }

        @Override public String getSourceFileURI(String type, String path) {
            if (path != null && !path.endsWith(".java")) {
                // Kotlin names the class in the place of the file where it put code of another file in.
                String uri = kotlin.uri(path.endsWith(".kt") ? path : type);
                if (uri != null) return uri;
            }
            String uri = super.getSourceFileURI(type, path);
            if (uri != null || path == null || !path.endsWith(".java")) return uri;
            try {
                String name = path.substring(0, path.length() - ".java".length()).replace('/', '.');
                IJavaProject project = projects.of(name);
                var found = project == null ? null : project.findType(name);
                if (found == null || !(found.getTypeRoot() instanceof IOrdinaryClassFile file)) return null;
                // Written as java-debug writes the others.
                String at = "/" + file.getParent().getParent().getElementName() + "/" + file.getParent().getElementName() + "/" + file.getElementName();
                return new URI("jdt", "contents", at, file.getHandleIdentifier(), null).toASCIIString();
            } catch (JavaModelException | URISyntaxException e) { return null; }
        }
    }

    /** The Kotlin files of the build. */
    private static class Kotlin {
        private final Projects projects;
        /** Each by its package and name (`com/acme/Cart.kt`), as a class says it, and by its own outermost classes. */
        private Map<String, String> files;

        Kotlin(Projects projects) { this.projects = projects; }

        /** The file with this name, or the one of this class; null for one of a library. */
        synchronized String uri(String name) {
            if (files == null) {
                files = new HashMap<>();
                for (IJavaProject one : projects.all) {
                    Path sources = one.getProject().getLocation().toPath().resolve("src");
                    if (!Files.isDirectory(sources)) continue;
                    try (var all = Files.walk(sources)) { all.filter(f -> f.toString().endsWith(".kt")).sorted().forEach(this::add); }
                    catch (IOException | UncheckedIOException e) { /* Those of a folder that cannot be read stay unknown. */ }
                }
            }
            int inner = name.indexOf('$', name.lastIndexOf('.') + 2);
            return files.get(inner < 0 || name.endsWith(".kt") ? name : name.substring(0, inner));
        }

        private void add(Path file) {
            // The folder need not say the package.
            Source source = Source.of(file);
            String uri = file.toUri().toASCIIString();
            files.putIfAbsent((source.of.isEmpty() ? "" : source.of.replace('.', '/') + "/") + file.getFileName(), uri);
            source.classes().forEach(name -> files.putIfAbsent(name, uri));
        }

        /** A file's package and lines. */
        private record Source(Path file, String of, List<String> lines) {
            private static final Pattern PACKAGE = Pattern.compile("\\s*package\\s+([\\w.`]+).*");
            private static final Pattern NAMED = Pattern.compile("\\s*@file:.*JvmName\\(\"([^\"]+)\".*");
            /** What stands at the beginning of a line outside any class: a class, or a function or property of the file itself. */
            private static final Pattern DECLARED = Pattern.compile("(?:(?:@[\\w.:]+(?:\\([^)]*\\))?|[a-z]+)\\s+)*?(?:(?:class|object|interface)\\s+(`[^`]+`|\\w+)|(?:fun(?!\\s+interface)|val|var)\\b).*", Pattern.UNICODE_CHARACTER_CLASS);

            static Source of(Path file) {
                List<String> lines = List.of();
                try { lines = new String(Files.readAllBytes(file), StandardCharsets.UTF_8).lines().toList(); } catch (IOException e) { /* It is gone. */ }
                return new Source(file, first(PACKAGE, lines).replace("`", ""), lines);
            }

            private static String first(Pattern pattern, List<String> lines) {
                return lines.stream().map(pattern::matcher).filter(Matcher::matches).map(m -> m.group(1)).findFirst().orElse("");
            }

            /** The outermost class that holds a line, from 1; java-debug looks in those inside it too. */
            String at(int line) {
                String own = own();
                for (int i = Math.min(line, lines.size()) - 1; i >= 0; i--) {
                    String name = declares(lines.get(i), own);
                    if (name != null) return name;
                }
                return null;
            }

            List<String> classes() {
                String own = own();
                return lines.stream().map(line -> declares(line, own)).filter(Objects::nonNull).distinct().toList();
            }

            /** The full name of the class that a line begins or adds to. */
            private String declares(String line, String own) {
                Matcher m = DECLARED.matcher(line);
                if (!m.matches()) return null;
                String name = m.group(1) == null ? own : m.group(1).replace("`", "");
                return of.isEmpty() ? name : of + "." + name;
            }

            /** The class of what stands in the file outside any other: `MainKt`. */
            private String own() {
                String named = first(NAMED, lines);
                if (!named.isEmpty()) return named;
                String stem = file.getFileName().toString().replaceFirst("\\.kt$", "").replaceAll("[^\\p{javaJavaIdentifierPart}]", "_");
                return (Character.isDigit(stem.charAt(0)) ? "_" : "") + stem.substring(0, 1).toUpperCase(Locale.ROOT) + stem.substring(1) + "Kt";
            }
        }
    }

    /**
     * Kotlin copies the body of an inline function (`forEach`) to where it is called. Those lines count as the one with the call,
     * not as lines of the other file, and what the compiler notes of it in variables is left out: `-` is in their names, with
     * which java-debug could evaluate nothing.
     */
    private static class Inlined {
        private static final Pattern LINES = Pattern.compile("(\\d+)(?:#(\\d+))?(?:,(\\d+))?:(\\d+)(?:,(\\d+))?");

        /** A class's table of lines: those of its own file, then for those copied from others the line of the call. */
        static ByteBuffer lines(ByteBuffer body) {
            String[] parts = text(body.duplicate()).split("\\*S Kotlin(?:Debug)?\n");
            String[] file = parts.length == 3 ? parts[1].split("\n", 4) : new String[0];
            if (file.length < 4 || !file[1].startsWith("+ 1 ")) return body;
            StringBuilder out = new StringBuilder(parts[0]).append("*S Kotlin\n*F\n").append(file[1]).append('\n').append(file[2]).append("\n*L\n");
            List<int[]> own = new ArrayList<>();
            for (int part = 1; part < 3; part++) {
                boolean calls = part == 2;
                int of = 1;
                for (String line : parts[part].split("\n")) {
                    Matcher m = LINES.matcher(line);
                    if (!m.matches()) continue;
                    if (m.group(2) != null) of = number(m.group(2));
                    int count = number(m.group(3)), from = number(m.group(4)), step = number(m.group(5));
                    if (of != 1 || calls && own.stream().anyMatch(r -> r[0] <= from && from < r[1])) continue;
                    own.add(new int[] {from, from + count * step});
                    out.append(m.group(1)).append("#1,").append(count).append(':').append(from).append(',').append(step).append('\n');
                }
            }
            byte[] all = out.append("*E\n").toString().getBytes(StandardCharsets.UTF_8);
            return ByteBuffer.allocate(4 + all.length).putInt(all.length).put(all).flip();
        }

        /** A method's variables. */
        static ByteBuffer variables(ByteBuffer body, boolean generic) {
            ByteBuffer out = ByteBuffer.allocate(body.remaining()).putInt(body.getInt());
            int count = body.getInt(), at = out.position(), kept = 0;
            out.putInt(0);
            for (int i = 0; i < count; i++) {
                int from = body.position();
                // Where its code begins, then its name and types, how long it is, and its slot.
                String name = text(body.position(from + 8));
                for (int types = generic ? 2 : 1; types > 0; types--) text(body);
                body.position(body.position() + 8);
                if (name.startsWith("$i$")) continue;
                out.put(body.duplicate().limit(body.position()).position(from));
                kept++;
            }
            return out.putInt(at, kept).flip();
        }

        private static int number(String digits) { return digits == null ? 1 : Integer.parseInt(digits); }

        private static String text(ByteBuffer from) {
            byte[] text = new byte[from.getInt()];
            from.get(text);
            return new String(text, StandardCharsets.UTF_8);
        }
    }

    /** Gives java-debug's `attach` the program that connected, whatever address it names. */
    private record Machines(Program program) implements IVirtualMachineManagerProvider {
        @Override public VirtualMachineManager getVirtualMachineManager() {
            return new AdvancedVirtualMachineManager() {
                @Override public List<AttachingConnector> attachingConnectors() {
                    AttachingConnector any = super.attachingConnectors().get(0);
                    var manager = this;
                    return List.of(new AttachingConnector() {
                        @Override public VirtualMachine attach(Map<String, ? extends Connector.Argument> a) throws IOException {
                            program.accept();
                            return manager.createVirtualMachine(program);
                        }
                        @Override public Map<String, Connector.Argument> defaultArguments() { return any.defaultArguments(); }
                        @Override public String description() { return any.description(); }
                        @Override public String name() { return any.name(); }
                        @Override public com.sun.jdi.connect.Transport transport() { return any.transport(); }
                    });
                }
            };
        }
    }

    /** The connection of the first program that came. Those after it (a build's other test processes) run on undebugged. */
    private static class Program extends Connection implements AutoCloseable {
        private static final byte[] HELLO = "JDWP-Handshake".getBytes();
        /** JDWP's VirtualMachine.Dispose: the program goes on without its debugger. */
        private static final byte[] DISPOSE = {0, 0, 0, 11, 0, 0, 0, 1, 0, 1, 6};
        /** JDWP's VirtualMachine.Exit, with the code of a program whose terminal closed. */
        private static final byte[] EXIT = {0, 0, 0, 15, 127, 0, 0, 1, 0, 1, 10, 0, 0, 0, (byte) 129};
        /** The questions whose answers say something of Kotlin's own, by their numbers. */
        private final Map<Integer, UnaryOperator<ByteBuffer>> asked = new ConcurrentHashMap<>();
        private final ServerSocket listener;
        private volatile Socket socket;
        private DataInputStream in;
        private OutputStream out;

        Program(ServerSocket listener) { this.listener = listener; }

        void accept() throws IOException {
            while (socket == null) {
                Socket came = listener.accept();
                try { greet(came); } catch (IOException e) { came.close(); continue; }
                came.setSoTimeout(0);
                came.setTcpNoDelay(true);
                in = new DataInputStream(new BufferedInputStream(came.getInputStream()));
                out = came.getOutputStream();
                socket = came;
            }
            start("Lenz debug others", () -> {
                while (true) {
                    try (Socket other = listener.accept()) {
                        greet(other);
                        other.getOutputStream().write(DISPOSE);
                        other.getInputStream().transferTo(OutputStream.nullOutputStream());
                    } catch (IOException e) { if (listener.isClosed()) return; }
                }
            });
        }

        /** Any program of this computer may come to the port: one that is no Java program does not keep the others out. */
        private static void greet(Socket came) throws IOException {
            came.setSoTimeout(2000);
            came.getOutputStream().write(HELLO);
            if (!Arrays.equals(came.getInputStream().readNBytes(HELLO.length), HELLO)) throw new IOException("not a Java program");
        }

        /** It ends where it is, without what it has to do at its end. */
        void exit() throws IOException { if (isOpen()) writePacket(EXIT); }

        @Override public byte[] readPacket() throws IOException {
            int length = in.readInt();
            if (length < 11 || length > 1 << 28) { close(); throw new IOException("not a Java program"); }
            byte[] packet = new byte[length];
            ByteBuffer.wrap(packet).putInt(length);
            in.readFully(packet, 4, length - 4);
            ByteBuffer said = ByteBuffer.wrap(packet);
            var plain = (packet[8] & 0x80) != 0 ? asked.remove(said.getInt(4)) : null;
            if (plain == null || said.getShort(9) != 0) return packet;
            try { return answer(packet, plain.apply(said.slice(11, length - 11))); }
            catch (RuntimeException e) { return packet; /* Written by another compiler. */ }
        }

        private static byte[] answer(byte[] packet, ByteBuffer body) {
            byte[] all = new byte[11 + body.remaining()];
            ByteBuffer.wrap(all).putInt(all.length).put(packet, 4, 7).put(body);
            return all;
        }

        @Override public synchronized void writePacket(byte[] packet) throws IOException {
            if (packet.length > 11 && packet[8] == 0) {
                int command = packet[9] << 8 | packet[10], id = ByteBuffer.wrap(packet).getInt(4);
                // ReferenceType.SourceDebugExtension, and Method.VariableTable without and with generic types.
                if (command == 0x20C) asked.put(id, Inlined::lines);
                else if (command == 0x602 || command == 0x605) asked.put(id, body -> Inlined.variables(body, command == 0x605));
            }
            out.write(packet);
        }
        @Override public void close() throws IOException { if (socket != null) socket.close(); }
        @Override public boolean isOpen() { return socket != null && !socket.isClosed(); }
    }
}
