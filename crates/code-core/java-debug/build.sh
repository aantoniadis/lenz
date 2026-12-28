#!/bin/sh
# Builds lenz-java-debug.jar from LenzDebug.java, the same bytes each time with the same JDK.
# Usage: build.sh <the folder of Eclipse JDT LS> <com.microsoft.java.debug.plugin-0.53.1.jar>
# Needs unzip and a JDK as JAVA_HOME or on PATH that reads the classes of that JDT LS (25 or newer from JDT LS 1.63).
set -eu
jdtls=$(cd "$1" && pwd); debug=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
cd "$(dirname "$0")"; here=$(pwd)
work=$(mktemp -d); trap 'rm -r "$work"' EXIT
bin=${JAVA_HOME:+$JAVA_HOME/bin/}
unzip -qo "$debug" 'lib/*' -d "$work"
unzip -qo "$jdtls"/plugins/org.eclipse.jdt.debug_*.jar jdimodel.jar -d "$work/lib"
"${bin}javac" --release 21 -nowarn -g:none -d "$work/out" -cp "$debug:$work/lib/*:$jdtls/plugins/*" LenzDebug.java
{ sed '/^$/d' MANIFEST.MF; echo "Lenz-Source: $(sha256sum LenzDebug.java | cut -c1-32)"; echo " $(sha256sum LenzDebug.java | cut -c33-64)"; } > "$work/MANIFEST.MF"
cd "$work/out"
find com -type f | LC_ALL=C sort > ../files
"${bin}jar" --create --file "$here/lenz-java-debug.jar" --manifest ../MANIFEST.MF --date 2026-01-01T00:00:00Z @../files -C "$here" fragment.xml
