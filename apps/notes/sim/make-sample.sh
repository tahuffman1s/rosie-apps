#!/bin/sh
# Usage: make-sample.sh DIR   creates DIR/notes with sample notes for the sim screenshots.
set -e
d="$1/notes"
mkdir -p "$d/work"
cat > "$d/Reading list.md" <<'EOF'
# Reading list

Books I want to get to this year, roughly in order.

- The Dispossessed
- A Pattern Language
- Piranesi
1. Finish the first one before the holidays

> Reading is the sole means by which we slip, involuntarily, often helplessly, into another's skin.

## Notes on style

Keep each entry short. A long line like this one wraps onto a second visual line so the soft wrap and the continuation rows can be checked on screen.

```
cargo run --example sample
```
EOF
printf 'Groceries\nmilk\neggs and milk\nbread\n' > "$d/Groceries.txt"
printf '# Meeting notes\n\nAgenda: milk run and budget.\n' > "$d/work/Meeting.md"
printf '# Ideas\n\n- e-ink drawing app\n- a habit tracker\n' > "$d/Ideas.md"
touch -d '2 days ago' "$d/Groceries.txt" "$d/Ideas.md"
