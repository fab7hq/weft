#!/bin/sh
# A fake agent with a fixed, repeatable load, run in a Weft pane as
#
#   sh fake_harness.sh idle
#   sh fake_harness.sh active <lines-per-second> <width> <seconds>
#
# It draws its prompt, `fake <mode> ready> `, and waits for one byte: the
# first byte typed starts the workload and is not echoed. From then on every
# byte typed is echoed back unchanged, at once (the terminal is raw).
#
# `idle` prints nothing else. `active` also prints `lines-per-second x
# seconds` lines, each exactly <width> characters and then CR LF, in ten
# ticks a second with the same number of lines each tick, so the bytes are
# the same on every run; only the time they take drifts by the cost of each
# tick's `sleep`. A line reads `out NNNNNN xxx…`, so it holds no `#`, `%`,
# `:` or `;`, which the echoed probes are made of. Lines-per-second must be a
# multiple of ten and width at least 12.
#
# `sleep 0.1` is not POSIX, but the sh of macOS and Linux both take it.

set -u
mode=${1:-idle}
rate=${2:-0}
width=${3:-80}
seconds=${4:-0}

stty raw -echo 2>/dev/null || true
printf 'fake %s ready> ' "$mode"
dd bs=1 count=1 of=/dev/null 2>/dev/null

if [ "$mode" = active ]; then
    per_tick=$((rate / 10))
    ticks=$((seconds * 10))
    fill=''
    while [ ${#fill} -lt $((width - 11)) ]; do
        fill="${fill}x"
    done
    (
        n=0
        t=0
        while [ "$t" -lt "$ticks" ]; do
            k=0
            while [ "$k" -lt "$per_tick" ]; do
                n=$((n + 1))
                printf 'out %06d %s\r\n' "$n" "$fill"
                k=$((k + 1))
            done
            t=$((t + 1))
            sleep 0.1
        done
    ) &
fi

# Not exec'd: this shell stays the pane's process and reaps the printer, so
# the printer's CPU time is counted in this process's children.
/bin/cat
wait
