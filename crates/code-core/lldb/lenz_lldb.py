"""What Lenz tells LLDB before a program starts. LLDB imports it by its path and calls `__lldb_init_module`; for a program in
Rust it then has the command `lenz_rust`.

Each part stands alone: one that this LLDB or this Rust does not know leaves the others working.
"""
import os
import subprocess

import lldb

# Step Into passes by the standard library's own functions, and those it writes for simple types.
STD = r"^<?&?(mut )?(dyn )?(core|std|alloc|hashbrown)::|^<(&|\[|\(|[iuf][0-9]+>|[iu]size>|str>|bool>|char>)"


def runs(debugger):
    def run(line):
        result = lldb.SBCommandReturnObject()
        debugger.GetCommandInterpreter().HandleCommand(line, result)
        return result.Succeeded()

    return run


def __lldb_init_module(debugger, _):
    run = runs(debugger)
    run(f"command script add -f {__name__}.once lenz_once")
    run(f"command script add -f {__name__}.rust_too lenz_rust")
    run(f"target stop-hook add -P {__name__}.Taken")
    # Asks no server on the internet for symbols: the first stop would wait for its answers.
    run("settings set symbols.enable-external-lookup false")
    run('settings set plugin.symbol-locator.debuginfod.server-urls ""')
    # The program's own, and no stop. LLDB would also keep the one that ends the program when its terminal goes away.
    run("process handle -p true -s false -n false SIGHUP SIGTERM SIGPIPE SIGALRM SIGUSR1 SIGUSR2")


def rust_too(debugger, _command, _result, _dict):
    run = runs(debugger)
    run(f"settings set target.process.thread.step-avoid-regexp {STD}")
    # `u8` and `i8` are numbers in Rust, and characters in C.
    run('type format add -f "unsigned decimal" "unsigned char"')
    run('type format add -f decimal char "signed char"')
    run(f"type summary add -F {__name__}.char char32_t")
    try:
        rust(run)
        repair_formatters()
    except Exception as why:
        print(f"Rust's own view of values is not there: {why}")


def rust(run):
    """The formatters and the sources of the Rust that the project is built with."""
    def ask(*args):
        return subprocess.run(["rustc", *args], capture_output=True, text=True, stdin=subprocess.DEVNULL).stdout

    root = ask("--print", "sysroot").strip()
    about = dict(line.split(": ", 1) for line in ask("-vV").splitlines() if ": " in line)
    etc, source = f"{root}/lib/rustlib/etc", f"{root}/lib/rustlib/src/rust"
    if os.path.isfile(f"{etc}/lldb_lookup.py"):
        run(f'command script import "{etc}/lldb_lookup.py"')
    if os.path.isfile(f"{etc}/lldb_commands"):
        run(f'command source -s 1 "{etc}/lldb_commands"')
    if os.path.isdir(source):
        version = about.get("release")
        built = [f"/rustc/{about.get('commit-hash')}", f"/rustc-{version}-src", f"/usr/src/debug/rust/rustc-{version}-src"]
        run("settings set target.source-map " + " ".join(f'"{folder}" "{source}"' for folder in built))


def char(value, _):
    number = value.GetValueAsUnsigned()
    return repr(chr(number)) if number < 0x110000 else ""


def once(debugger, _command, _result, _dict):
    """A line of `println!`, or of a `for` in C, has several places in one function: its breakpoint stops at the first. Each copy that
    the compiler wrote into a caller is a function of its own."""
    def address(place):
        loaded = place.GetLoadAddress()
        return loaded if loaded != lldb.LLDB_INVALID_ADDRESS else place.GetAddress().GetFileAddress()

    for breakpoint in debugger.GetSelectedTarget().breakpoint_iter():
        first = {}
        for place in sorted(breakpoint, key=address):
            at = place.GetAddress()
            function = at.GetFunction()
            copy = at.GetBlock().GetContainingInlinedBlock()
            of = (copy.GetRangeStartAddress(0) if copy.IsValid() else function.GetStartAddress() if function else at).GetFileAddress()
            place.SetEnabled(first.setdefault((of, at.GetLineEntry().GetLine()), place.GetID()) == place.GetID())


class Taken:
    """A place may be taken away while the program stands on it: by `once`, or by the user. LLDB then knows no reason for
    that trap. Goes on from one that the program does not have itself."""
    def __init__(self, target, _args, _dict):
        self.target = target

    def handle_stop(self, context, _stream):
        thread = context.GetThread()
        words = thread.GetStopDescription(80) or ""
        machine = self.target.GetTriple().split("-")[0]
        if not ("SIGTRAP" in words or "EXC_BREAKPOINT" in words) or machine not in ("x86_64", "aarch64", "arm64"):
            return True
        # x86 stands behind its trap, Arm on it.
        code = thread.GetProcess().ReadMemory(thread.GetFrameAtIndex(0).GetPC() - 1, 5, lldb.SBError()) or bytes(0)
        own = code[:1] == b"\xcc" if machine == "x86_64" else int.from_bytes(code[1:], "little") & 0xFFE0001F == 0xD4200000
        return own or len(code) < 5


def repair_formatters():
    """Two differences between LLDB's versions that Rust's formatters do not allow for."""
    # LLDB 18 lacks two methods that they call.
    def synthetic(value):
        value = lldb.SBValue(value)
        value.SetPreferSyntheticValue(True)
        return value

    if not hasattr(lldb.SBValue, "GetValueAsAddress"):
        lldb.SBValue.GetValueAsAddress = lambda value: value.GetValueAsUnsigned()
    if not hasattr(lldb.SBValue, "GetSyntheticValue"):
        lldb.SBValue.GetSyntheticValue = synthetic

    # Before 23 it names an enum's variant by the lower 32 bits of its number: they find none, and show another one.
    try:
        from lldb_providers import ClangEncodedEnumProvider as Enum
        was = Enum._getCurrentVariantIndex
    except (ImportError, AttributeError):
        return

    def index(self, variants):
        fits = []
        for i in range(variants.GetNumChildren()):
            variant = variants.GetChildAtIndex(i)
            number = variant.GetChildMemberWithName("$discr$")
            if number.IsValid() and variant.GetName() == f"$variant${number.GetValueAsUnsigned() & 0xffffffff}":
                fits.append(i)
        return fits[0] if len(fits) == 1 else was(self, variants)

    Enum._getCurrentVariantIndex = index
