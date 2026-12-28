# Becomes GDB for a program that waits in its tab: its text goes there, and what is typed there is the program's.
gdb=$1 d=$2 language=$3 tty=$(cat "$2/tty")
cat > "$d/commands" <<'LENZ_GDB'
set debuginfod enabled off
set breakpoint pending on
# Rust 1.88 gave the function another path.
define lenz_panics
  break __rustc::rust_panic
  set $lenz_new = $bpnum
  break rust_panic
  set $lenz_old = $bpnum
end
define lenz_no_panics
  delete $lenz_new $lenz_old
end
# Its adapter would go on showing the values of before a change (`x = 1`).
python
def lenz_forget(_):
    from gdb.dap import varref
    for variable in varref.all_variables:
        variable.reset_children()

# It says that a program ended by a signal ended with 0. The program's tab ends as a shell says it.
import os
lenz_folder = os.environ.pop("LENZ_GDB_FOLDER")
gdb.execute("unset environment LENZ_GDB_FOLDER")
def lenz_ended(event):
    signal = gdb.convenience_variable("_exitsignal")
    if not hasattr(event, "exit_code") and signal is not None:
        with open(lenz_folder + "/signal", "w") as file:
            file.write(str(128 + int(signal)))

gdb.events.exited.connect(lenz_ended)
gdb.events.memory_changed.connect(lenz_forget)
gdb.events.register_changed.connect(lenz_forget)
end
LENZ_GDB
set -- -q -i=dap -ix "$d/commands" -iex "set inferior-tty $tty"
# Rust's own view of values, of the Rust that the project is built with.
if [ "$language" = rust ]; then
    etc=$(rustc --print sysroot 2> /dev/null)/lib/rustlib/etc
    if [ -f "$etc/gdb_lookup.py" ]; then
        export PYTHONPATH="$etc${PYTHONPATH:+:$PYTHONPATH}"
        set -- "$@" -d "$etc" -iex "add-auto-load-safe-path $etc"
    fi
fi
# It starts programs by this shell.
LENZ_GDB_FOLDER=$d SHELL=/bin/sh exec "$gdb" "$@"
