#!/usr/bin/env bash
# Lenz's report formatter for Bats 1.9 and newer: turns the results that Bats writes to its formatters into the lines of a run's
# report, one JSON object each (see test_report.rs). It prints nothing and works on the Bash 3.2 of macOS.
trap '' INT
[ -n "${LENZ_TEST_REPORT:-}" ] || exec cat > /dev/null
exec 3>> "$LENZ_TEST_REPORT"
# Bytes, not characters: `read` takes the end of a line for a part of a character that a test began and did not finish.
LC_ALL=C

# The most kept of what a failed test says.
LIMIT=65536
# How Bats finds a test in a line, and where a failure was.
TEST='^[[:blank:]]*@test[[:blank:]]+(.*[^[:blank:]])[[:blank:]]+\{(.*)$'
FUNCTION='[[:blank:]]*([^[:blank:]()]+)[[:blank:]]*\(?\)?[[:blank:]]+\{[[:blank:]]+#[[:blank:]]*@test[[:blank:]]*$'
PLACE='^[ (]*(from function `([^'\'']*)'\'' )?in (test )?file (.*), line ([0-9]+)[,)]$'
RESULT='^(not )?ok [0-9]+ (.*)$'
SKIPPED='^(.*) # skip ?(.*)$'
TIMED='^(.*) in [0-9]+ms$'
EXPECTED='^expected +: (.*)$'
ACTUAL='^actual +: (.*)$'

file='' names=() lines=() examples=0 failures=0 open='' since=0

# The text $1 as JSON, in `said`.
json() {
  local s=$1 c code
  s=${s//\\/\\\\}; s=${s//\"/\\\"}; s=${s//$'\n'/\\n}; s=${s//$'\t'/\\t}; s=${s//$'\r'/\\r}
  if [[ $s == *[[:cntrl:]]* ]]; then
    for code in 01 02 03 04 05 06 07 08 0b 0c 0e 0f 10 11 12 13 14 15 16 17 18 19 1a 1b 1c 1d 1e 1f 7f; do
      printf -v c "\\x$code"
      s=${s//"$c"/\\u00$code}
    done
  fi
  said="\"$s\""
}

# The tests of the file that this run is for, and their lines. Bats compares its filter with the names as they are written.
load() {
  local text n=0
  names=() lines=()
  while IFS= read -r text || [ -n "$text" ]; do
    n=$((n + 1)) text=${text%$'\r'}
    if [[ $text =~ $TEST ]] || [[ $text =~ $FUNCTION ]]; then
      text=${BASH_REMATCH[1]#[\'\"]} text=${text%[\'\"]}
      [[ -n ${LENZ_BATS_FILTER:-} && ! $text =~ $LENZ_BATS_FILTER ]] || { names+=("$text"); lines+=("$n"); }
    fi
  done < "$file"
}

# The test that a result calls $1: its `name` in the file and its `line`.
find() {
  local i
  name=$1 line=1
  for ((i = 0; i < ${#names[@]}; i++)); do
    if [ "${names[i]}" = "$1" ]; then line=${lines[i]}; return; fi
  done
  if [[ $1 =~ $TIMED ]]; then find "${BASH_REMATCH[1]}"; return; fi
  # Bats may have read this one's `$` and the like as Bash does: the first of those that had no result.
  for ((i = 0; i < ${#names[@]}; i++)); do
    if [[ ${names[i]} == *[\$\`\"\\]* && ${lines[i]} != 0 ]]; then name=${names[i]} line=${lines[i]} lines[i]=0; return; fi
  done
}

# Microseconds, where Bash knows them.
now() { at=${EPOCHREALTIME:-0}; at=${at/[.,]/}; }

# Writes the result that is `open`, with what was said after it.
result() {
  [ -n "$open" ] || return 0
  local head message=null values='' frames='' expected='' actual='' both=0 text rest at took
  now; took=$((at - since))
  examples=$((examples + 1))
  json "$file"; head="{\"event\":\"example\",\"file\":$said,\"line\":$line,\"status\":\"$open\",\"extent\":\"$extent\",\"duration\":$((took / 1000000)).$(printf %06d $((took % 1000000)))"
  json "$name"; head+=",\"name\":$said"
  if [ "$open" = failed ] || [ "$open" = error ]; then
    failures=$((failures + 1))
    rest=''
    while IFS= read -r text; do
      if [[ $text =~ $PLACE ]]; then
        local label=${BASH_REMATCH[2]} where=${BASH_REMATCH[4]} row=${BASH_REMATCH[5]}
        [[ $where == /* ]] || where=${BATS_CWD:-$PWD}/$where
        json "$where"; where=$said; json "$label"
        frames+="${frames:+,}{\"file\":$where,\"line\":$row,\"label\":$said}"
        continue
      fi
      rest+="${rest:+$'\n'}$text"
      # What bats-assert says of two values.
      if [[ $text =~ $EXPECTED ]]; then expected=${BASH_REMATCH[1]} both=$((both | 1)); elif [[ $text =~ $ACTUAL ]]; then actual=${BASH_REMATCH[1]} both=$((both | 2)); fi
    done <<< "$notes"
    notes=${rest#"${rest%%[![:space:]]*}"}
    if [ $both = 3 ]; then json "$expected"; values=",\"kind\":\"text\",\"expected\":$said"; json "$actual"; values+=",\"actual\":$said"; fi
  fi
  if [ -n "$notes" ]; then json "$notes"; message=$said; fi
  printf '%s,"message":%s%s,"backtrace":[%s]}\n' "$head" "$message" "$values" "$frames" >&3
  open=''
}

printf '{"event":"start","framework":"bats"}\n' >&3
notes=''
while IFS= read -r text || [ -n "$text" ]; do
  case $text in
    '#'*)
      text=${text:1:$LIMIT}
      [ -z "$open" ] || [ ${#notes} -gt $LIMIT ] || notes+="${notes:+$'\n'}${text# }"
      ;;
    'suite '*)
      result
      file=${text#suite }
      load
      ;;
    'begin '*)
      result
      text=${text#begin }
      find "${text#* }"
      now; since=$at
      json "$file"; head=$said; json "$name"
      printf '{"event":"begin","file":%s,"line":%s,"name":%s}\n' "$head" "$line" "$said" >&3
      begun=1
      ;;
    'ok '* | 'not ok '*)
      result
      [[ $text =~ $RESULT ]] || continue
      failed=${BASH_REMATCH[1]} text=${BASH_REMATCH[2]} notes='' extent=test open=passed
      if [ -n "$failed" ]; then open=failed; elif [[ $text =~ $SKIPPED ]]; then open=skipped notes=${BASH_REMATCH[2]}; fi
      # Without a beginning it is what fails around the tests: `setup_file failed`.
      if [ -z "${begun:-}" ]; then extent=package line=1 name="${file##*/}: $text"; [ $open = skipped ] || open=error; now; since=$at; fi
      begun=''
      # A passed or skipped one has nothing more to say.
      [ -n "$failed" ] || result
      ;;
  esac
done
result
printf '{"event":"finish","examples":%s,"failures":%s}\n' "$examples" "$failures" >&3
