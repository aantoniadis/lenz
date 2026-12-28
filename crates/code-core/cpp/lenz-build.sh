# What Lenz runs in a tab for C and C++: it builds a program and becomes it. Lenz writes `lenz-find.cmake` into it.
#   cmake <project> <build folder> <options> target|files|tests <wanted> <arguments>...
#   ctest <project> <build folder> <options> - - <arguments>...
#   file <source> <program> <options> <arguments>...
#   command <build command> <program> <arguments>...
# <options> are written as in a shell; what is <wanted> stands apart by `;`. LENZ_RESULTS is the folder for the results of
# tests, LENZ_GTEST and LENZ_CATCH choose the tests of the two libraries, and LENZ_RUNNER starts a program for its debugger.
results=$LENZ_RESULTS gtest=$LENZ_GTEST catch=$LENZ_CATCH runner=$LENZ_RUNNER
unset LENZ_RESULTS LENZ_GTEST LENZ_CATCH
[ "$runner" ] || unset LENZ_RUNNER

say() { printf '\033[2m$ %s\033[0m\n' "$*"; }
fail() { printf '%s\n' "$*" >&2; exit 1; }
# Becomes the program.
start() {
    [ "$runner" ] && exec /bin/sh "$runner" "$@"
    exec "$@"
}

mode=$1; shift
case $mode in
file)
    source=$1 program=$2 options=$3; shift 3
    case $source in *.c) compiler=${CC:-cc};; *) compiler=${CXX:-c++};; esac
    mkdir -p "${program%/*}" || exit 1
    say "$compiler -g $source $options"
    # The options come last: libraries are read after what needs them. The compiler may have words of its own (`ccache g++`).
    eval "$compiler -g \"\$source\" $options -o \"\$program\"" || exit 1
    start "$program" "$@";;
command)
    build=$1 program=$2; shift 2
    if [ "$build" ]; then say "$build"; sh -c "$build" || exit; fi
    [ -x "$program" ] || fail "There is no program $program after the build"
    start "$program" "$@";;
esac

project=$1 build=$2 options=$3 what=$4 wanted=$5; shift 5
command -v cmake > /dev/null || fail "CMake is not on PATH: install it, or set PATH in the environment of providers.cpp"
query=$build/.cmake/api/v1/query/client-lenz
configure() {
    mkdir -p "$query" && : > "$query/codemodel-v2" || exit 1
    say "cmake -S $project -B $build${options:+ $options}"
    eval "cmake -S \"\$project\" -B \"\$build\" $options" || exit
}
if [ ! -f "$build/CMakeCache.txt" ]; then
    # Git does not list a folder that Lenz made.
    [ -d "$build" ] || { mkdir -p "$build" && echo '*' > "$build/.gitignore"; }
    # Without a kind of build a program would have nothing for a debugger.
    options="-DCMAKE_BUILD_TYPE=Debug -DCMAKE_EXPORT_COMPILE_COMMANDS=ON${options:+ $options}"
    configure
elif [ "$options" ] || [ ! -f "$query/codemodel-v2" ] || ! ls "$build"/.cmake/api/v1/reply/index-*.json > /dev/null 2>&1; then
    # Without an answer to the query CMake came to no end the last time.
    configure
fi
# Else `make` builds one file after another.
: "${CMAKE_BUILD_PARALLEL_LEVEL:=$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)}"
export CMAKE_BUILD_PARALLEL_LEVEL

if [ "$mode" = ctest ]; then
    say "cmake --build $build"
    cmake --build "$build" || exit
    exec ctest --test-dir "$build" --output-on-failure "$@"
fi

d=$(mktemp -d "${TMPDIR:-/tmp}/lenz-build-XXXXXX") || exit 1
trap 'rm -rf "$d"' EXIT
out=$d/programs
cat > "$d/find.cmake" <<'LENZ_FIND'
@FIND@
LENZ_FIND
find() { : > "$out"; cmake "-DBUILD=$build" "-DWHAT=$what" "-DWANTED=$wanted" "-DOUT=$out" -P "$d/find.cmake" || exit 1; [ "$(sed 1d "$out")" ]; }
# A program that is not there may be new.
find || { configure; find; } || case $what in
target) fail "The project has no program $wanted";;
files) fail "No program of the project is built from $wanted: add it to one in CMakeLists.txt";;
*) fail "No program of the project is linked with GoogleTest or Catch2";;
esac
targets() { sed 1d "$out" | cut -d ' ' -f 1; }
while :; do
    configuration=$(sed -n 1p "$out") targets=$(targets) failed=0
    say "cmake --build $build${configuration:+ --config $configuration} --target" $targets
    cmake --build "$build" ${configuration:+--config "$configuration"} --target $targets || failed=$?
    # CMake configures again by itself in a build: programs may have come, gone or moved.
    find || exit $((failed ? failed : 1))
    [ "$(targets)" = "$targets" ] || continue
    [ "$failed" -eq 0 ] || exit "$failed"
    break
done
programs=$(sed '1d; s/^[^ ]* //' "$out")
if [ "$runner" ]; then
    kind=${configuration:-$(sed -n 's/^CMAKE_BUILD_TYPE:[^=]*=//p' "$build/CMakeCache.txt")}
    case $kind in
    '' | Release | MinSizeRel)
        grep -q '^CMAKE_C[X_]*FLAGS:[^=]*=.*-g' "$build/CMakeCache.txt" ||
            say "The build in $build has no debug information (CMAKE_BUILD_TYPE is ${kind:-empty}): add -DCMAKE_BUILD_TYPE=Debug to the CMake arguments";;
    esac
fi
rm -rf "$d"; trap - EXIT

if [ ! "$results" ] && [ "$what" != tests ]; then
    [ "$(printf '%s\n' "$programs" | wc -l)" -eq 1 ] || fail "Several programs are built from $wanted: choose one as Target"
    start "$programs" "$@"
fi

# Only those that have one of the libraries in them: another is a program of the project's own, which would just start.
if [ "$what" != target ]; then
    programs=$(printf '%s\n' "$programs" | while IFS= read -r program; do
        grep -q -a -e _ZN5Catch -e _ZN7testing -e 'Google Test' "$program" && printf '%s\n' "$program"
    done)
    of=$wanted; [ "$what" = tests ] && of="the project"
    [ "$programs" ] || fail "No program of $of has tests of GoogleTest or Catch2"
fi

# Each library's own way to choose tests and to write their results.
tests() {
    program=$1 number=$2; shift 2
    if grep -q -a -e _ZN5Catch "$program"; then
        # The words are Catch2's own names of tests.
        [ "$catch" ] && set -- "$catch" "$@"
        if [ ! "$results" ]; then :
        # Catch2 2 has one reporter at a time.
        elif grep -q -a -e _ZN5Catch5clara "$program"; then
            echo "Catch2 2 writes its results for Lenz only: they are in the list of tests"
            set -- --reporter xml --out "$results/$number.xml" "$@"
        else set -- --reporter console --reporter "xml::out=$results/$number.xml" "$@"; fi
    else
        [ "$gtest" ] && set -- "--gtest_filter=$gtest" "$@"
        [ "$results" ] && set -- "--gtest_output=xml:$results/$number.xml" "$@"
    fi
    say "${program##*/}"
    if [ "$last" ]; then start "$program" "$@"; fi
    if [ "$runner" ]; then /bin/sh "$runner" "$program" "$@"; else "$program" "$@"; fi
}
count=$(printf '%s\n' "$programs" | wc -l) number=0 failed=0 last=
[ "$count" -gt 1 ] && [ "$runner" ] && echo "The debugger takes the first of $count test programs"
old=$IFS IFS='
'
set -f
for program in $programs; do
    IFS=$old
    number=$((number + 1))
    # Of one, or the last that passes, the tab says how it ended.
    [ "$number" -eq "$count" ] && [ "$failed" -eq 0 ] && last=1
    tests "$program" "$number" "$@" || failed=$?
done
exit "$failed"
