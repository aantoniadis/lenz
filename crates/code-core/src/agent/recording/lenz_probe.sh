# Lenz's Recording probe helper for Bash (4.2 or later). A Recording's driver sources it (its path is in
# LENZ_PROBE_HELPER) and runs what it observes with `lenz_probe_record`: `lenz_probe_record source "$PWD/deploy.sh"
# staging`, or a function the driver sourced. While that runs, DEBUG and RETURN traps write each watched step's value
# as one JSON line to the file in LENZ_PROBE_FILE. A value is read just after its line ran: when its function or file
# reaches its next command, or returns. A line that runs again in a loop is another hit. The steps come from the file
# in LENZ_PROBE_STEPS, one per line: absolute path, line (from 1) and a variable's name, separated by tabs. Lenz
# removes this file with the rest of the Recording's private folder.
if [[ -z ${BASH_VERSINFO[0]-} ]] || (( BASH_VERSINFO[0] < 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] < 2) )); then
  printf "Lenz's probe helper needs Bash 4.2 or later; this is %s\n" "${BASH_VERSION:-not Bash}" >&2
  exit 2
fi

declare -gA __lenz_names=() __lenz_hits=() __lenz_real=()
declare -ga __lenz_pending=()
declare -gi __lenz_written=0
__lenz_max_hits=5000
__lenz_max_text=500

# A file as the steps name it: absolute, its folder's links resolved.
__lenz_resolve() {
  local __lenz_p=$1 __lenz_dir
  [[ $__lenz_p == /* ]] || __lenz_p=$PWD/$__lenz_p
  __lenz_dir=${__lenz_p%/*}
  __lenz_dir=$(cd -P -- "${__lenz_dir:-/}" 2>/dev/null && pwd -P) || { printf '%s' "$__lenz_p"; return; }
  printf '%s/%s' "${__lenz_dir%/}" "${__lenz_p##*/}"
}

while IFS=$'\t' read -r __lenz_f __lenz_l __lenz_n; do
  __lenz_n=${__lenz_n#\$}
  [[ $__lenz_n =~ ^[A-Za-z_][A-Za-z0-9_]*$ && $__lenz_l =~ ^[0-9]+$ ]] || continue
  __lenz_names["$__lenz_f:$__lenz_l"]+="${__lenz_names["$__lenz_f:$__lenz_l"]:+ }$__lenz_n"
  __lenz_r=$(__lenz_resolve "$__lenz_f")
  [[ $__lenz_r == "$__lenz_f" ]] || __lenz_names["$__lenz_r:$__lenz_l"]+="${__lenz_names["$__lenz_r:$__lenz_l"]:+ }$__lenz_n"
done < "$LENZ_PROBE_STEPS"
unset __lenz_f __lenz_l __lenz_n __lenz_r
exec {__lenz_fd}>>"$LENZ_PROBE_FILE"

# Writes the values of the names watched at "file:line" (the watched key) as the current scope sees them.
__lenz_write() {
  local __lenz_key=$1 __lenz_name __lenz_v __lenz_d __lenz_flags __lenz_hit
  for __lenz_name in ${__lenz_names[$__lenz_key]-}; do
    __lenz_d=$(declare -p -- "$__lenz_name" 2>/dev/null) || continue
    # `declare -a hosts=(...)`: an array reads as Bash prints it; a scalar as its value.
    __lenz_flags=${__lenz_d#declare -}
    __lenz_flags=${__lenz_flags%% *}
    case $__lenz_flags in
      *[aA]*) __lenz_v=${__lenz_d#*=} ;;
      *) [[ $__lenz_d == *=* ]] || continue; __lenz_v=${!__lenz_name-} ;;
    esac
    __lenz_hit=$(( ${__lenz_hits["$__lenz_key $__lenz_name"]:-0} + 1 ))
    __lenz_hits["$__lenz_key $__lenz_name"]=$__lenz_hit
    (( ++__lenz_written > __lenz_max_hits )) && continue
    (( ${#__lenz_v} > __lenz_max_text )) && __lenz_v="${__lenz_v:0:__lenz_max_text}…"
    __lenz_v=${__lenz_v//\\/\\\\}
    __lenz_v=${__lenz_v//\"/\\\"}
    __lenz_v=${__lenz_v//$'\n'/\\n}
    __lenz_v=${__lenz_v//$'\r'/\\r}
    __lenz_v=${__lenz_v//$'\t'/\\t}
    __lenz_v=${__lenz_v//[$'\001'-$'\037']/}
    local __lenz_at=${__lenz_key%:*}
    __lenz_at=${__lenz_at//\\/\\\\}
    printf '{"anchor": "%s:%s", "name": "%s", "value": "%s", "hit": %d}\n' "${__lenz_at//\"/\\\"}" "${__lenz_key##*:}" "$__lenz_name" "$__lenz_v" "$__lenz_hit" >&"$__lenz_fd"
  done
}

# The DEBUG trap: before a command runs, the line before it in this scope has finished.
__lenz_debug() {
  local __lenz_src=$1 __lenz_line=$2 __lenz_depth=$3 __lenz_key
  if [[ -n ${__lenz_pending[__lenz_depth]-} ]]; then
    __lenz_write "${__lenz_pending[__lenz_depth]}"
    __lenz_pending[__lenz_depth]=
  fi
  [[ -n $__lenz_src ]] || return 0
  if [[ -z ${__lenz_real[$__lenz_src]+set} ]]; then __lenz_real[$__lenz_src]=$(__lenz_resolve "$__lenz_src"); fi
  __lenz_key="${__lenz_real[$__lenz_src]}:$__lenz_line"
  if [[ -n ${__lenz_names[$__lenz_key]-} ]]; then __lenz_pending[__lenz_depth]=$__lenz_key; fi
  return 0
}

# The RETURN trap: a function or sourced file ends, still in its scope.
__lenz_return() {
  local __lenz_depth=$1
  if [[ -n ${__lenz_pending[__lenz_depth]-} ]]; then
    __lenz_write "${__lenz_pending[__lenz_depth]}"
    __lenz_pending[__lenz_depth]=
  fi
  return 0
}

# Runs its arguments as a command with the probes on and returns its status.
lenz_probe_record() {
  local __lenz_status __lenz_t=$-
  set -T
  trap '__lenz_return "${#FUNCNAME[@]}"' RETURN
  trap '__lenz_debug "${BASH_SOURCE[0]}" "$LINENO" "${#FUNCNAME[@]}"' DEBUG
  "$@"
  __lenz_status=$?
  trap - DEBUG RETURN
  [[ $__lenz_t == *T* ]] || set +T
  local __lenz_d
  for __lenz_d in "${!__lenz_pending[@]}"; do
    [[ -n ${__lenz_pending[__lenz_d]-} ]] && __lenz_write "${__lenz_pending[__lenz_d]}"
  done
  __lenz_pending=()
  return "$__lenz_status"
}
