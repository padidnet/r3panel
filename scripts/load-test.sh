#!/bin/sh
# Bounded concurrent HTTP load smoke for capacity and isolation validation.
#
# Usage: scripts/load-test.sh --host HOST --url URL --count N --concurrency C
#          [--allow CODE[,CODE...]] [--header 'Name: value'] [--insecure]
#          [--timeout SECONDS]
#
# Prints status_<code>=<count> lines and aggregate counters. Exits non-zero if
# any response falls outside the allowed status list or responses are missing.
set -eu

usage() {
    cat <<'USAGE'
usage: scripts/load-test.sh --host HOST --url URL --count N --concurrency C
         [--allow CODE[,CODE...]] [--header 'Name: value'] [--insecure]
         [--timeout SECONDS]
USAGE
}

if [ "${1:-}" = "--worker" ]; then
    set -- -sS -o /dev/null -w '%{http_code}' --max-time "$LOAD_TIMEOUT" \
        -H "Host: $LOAD_HOST"
    if [ "$LOAD_INSECURE" = "1" ]; then
        set -- "$@" --insecure
    fi
    if [ -n "$LOAD_HEADER" ]; then
        set -- "$@" -H "$LOAD_HEADER"
    fi
    set -- "$@" "$LOAD_URL"
    code=$(curl "$@" 2>/dev/null || true)
    printf '%s\n' "${code:-000}"
    exit 0
fi

HOST=
URL=
COUNT=
CONCURRENCY=1
ALLOW=200
HEADER=
INSECURE=0
TIMEOUT=10

while [ "$#" -gt 0 ]; do
    case "$1" in
        --host)
            [ "$#" -ge 2 ] || { usage >&2; exit 2; }
            HOST=$2
            shift 2
            ;;
        --url)
            [ "$#" -ge 2 ] || { usage >&2; exit 2; }
            URL=$2
            shift 2
            ;;
        --count)
            [ "$#" -ge 2 ] || { usage >&2; exit 2; }
            COUNT=$2
            shift 2
            ;;
        --concurrency)
            [ "$#" -ge 2 ] || { usage >&2; exit 2; }
            CONCURRENCY=$2
            shift 2
            ;;
        --allow)
            [ "$#" -ge 2 ] || { usage >&2; exit 2; }
            ALLOW=$2
            shift 2
            ;;
        --header)
            [ "$#" -ge 2 ] || { usage >&2; exit 2; }
            HEADER=$2
            shift 2
            ;;
        --timeout)
            [ "$#" -ge 2 ] || { usage >&2; exit 2; }
            TIMEOUT=$2
            shift 2
            ;;
        --insecure)
            INSECURE=1
            shift
            ;;
        --help|-h)
            usage
            exit 0
            ;;
        *)
            echo "load-test: unknown option $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

[ -n "$HOST" ] && [ -n "$URL" ] && [ -n "$COUNT" ] || {
    usage >&2
    exit 2
}
for value in "$COUNT" "$CONCURRENCY" "$TIMEOUT"; do
    case "$value" in
        ''|*[!0-9]*)
            echo "load-test: numeric argument required, got '$value'" >&2
            exit 2
            ;;
    esac
done
[ "$COUNT" -gt 0 ] && [ "$CONCURRENCY" -gt 0 ] && [ "$TIMEOUT" -gt 0 ] || {
    echo "load-test: count, concurrency and timeout must be positive" >&2
    exit 2
}

SELF="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)/$(basename -- "$0")"
RESULTS="$(mktemp "${TMPDIR:-/tmp}/r3panel-load.XXXXXX")"
trap 'rm -f "$RESULTS"' 0 1 2 3 15

LOAD_HOST=$HOST
LOAD_URL=$URL
LOAD_HEADER=$HEADER
LOAD_INSECURE=$INSECURE
LOAD_TIMEOUT=$TIMEOUT
export LOAD_HOST LOAD_URL LOAD_HEADER LOAD_INSECURE LOAD_TIMEOUT

start_ns=$(date +%s%N)
seq 1 "$COUNT" | xargs -P "$CONCURRENCY" -n 1 sh -c '"$1" --worker >> "$2"' _ "$SELF" "$RESULTS"
end_ns=$(date +%s%N)

produced=$(wc -l < "$RESULTS" | tr -d ' ')
if [ "$produced" -ne "$COUNT" ]; then
    echo "load-test: expected $COUNT responses, got $produced" >&2
    exit 1
fi
elapsed_ms=$(( (end_ns - start_ns) / 1000000 ))

allowed=0
rejected=0
summary=$(sort "$RESULTS" | uniq -c | awk '{print $1 ":" $2}')
for pair in $summary; do
    count=${pair%%:*}
    code=${pair#*:}
    printf 'status_%s=%s\n' "$code" "$count"
    case ",$ALLOW," in
        *",$code,"*) allowed=$((allowed + count)) ;;
        *) rejected=$((rejected + count)) ;;
    esac
done

rps=$(awk -v n="$COUNT" -v ms="$elapsed_ms" 'BEGIN { if (ms <= 0) ms = 1; printf "%.1f", n * 1000 / ms }')
printf 'total=%s\nallowed=%s\nrejected=%s\nelapsed_ms=%s\nrequests_per_second=%s\n' \
    "$COUNT" "$allowed" "$rejected" "$elapsed_ms" "$rps"
[ "$rejected" -eq 0 ]
