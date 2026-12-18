#!/bin/sh
# Builds mGBA's test suite (github.com/mgba-emu/suite, MIT) to run without a person at the
# keys, for tests/mgba_suite.rs. Needs arm-none-eabi-gcc (with newlib) and Python, and:
#   SUITE   a checkout of mgba-emu/suite
#   LIBGBA  a checkout of devkitPro/libgba
# The stand-ins here take the place of devkitPro's start-up code and of what only the
# suite's on-screen parts use. Prints where the log is (INKBOY_MGBA_LOG); the ROM is
# out/suite.gba (INKBOY_MGBA_SUITE).
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
: "${SUITE:?set SUITE}" "${LIBGBA:?set LIBGBA}"
OUT="$HERE/out"; rm -rf "$OUT"; mkdir -p "$OUT/o"
# The suite's main, its own main renamed, its log kept in work memory, and ours after it.
sed -e 's/^int main(void) {/int orig_main(void) {/' \
    -e 's/vs8\* sbase = (vs8\*) SRAM + location;/vs8* sbase = (vs8*) logbuf + location;/' \
    -e 's/if (location + i >= 0x8000) {/if (location + i >= sizeof(logbuf) - 2) {/' \
    -e 's/^void nocash_printf(const char\* str) {/__attribute__((section(".sbss"), used)) char logbuf[0x30000];\nvoid nocash_printf(const char* str) {/' \
    "$SUITE/src/main.c" > "$OUT/main.c"
cat "$HERE/headless-main.c" >> "$OUT/main.c"
ARCH="-mthumb -mthumb-interwork -march=armv4t -mcpu=arm7tdmi"
FL="$ARCH -O2 -ffunction-sections -fdata-sections -I$SUITE/include -I$LIBGBA/include -I$HERE/gen -std=gnu11 -Wno-implicit-function-declaration"
for f in "$SUITE"/src/*.c "$OUT/main.c" "$HERE"/gen/*.c "$LIBGBA"/src/interrupt.c "$LIBGBA"/src/input.c \
         "$LIBGBA"/src/CpuSet.c "$LIBGBA"/src/Compression.c "$LIBGBA"/src/IntrWait.c "$LIBGBA"/src/AffineSet.c; do
    b=$(basename "$f" .c)
    case "$f" in "$SUITE/src/main.c"|"$SUITE/src/video.c"|"$SUITE/src/mgba.c") continue;; esac
    arm-none-eabi-gcc $FL -c "$f" -o "$OUT/o/$b.o"
done
for f in "$SUITE"/src/*.s "$SUITE"/src/tests/*.s "$LIBGBA"/src/*.s "$HERE/crt0.s"; do
    b=$(basename "$f" .s)
    case "$b" in MultiBoot|Sound) continue;; esac
    arm-none-eabi-gcc $ARCH -I"$SUITE/include" -x assembler-with-cpp -c "$f" -o "$OUT/o/s_$b.o"
done
arm-none-eabi-gcc $ARCH -nostartfiles -T "$HERE/link.ld" -specs=nosys.specs -Wl,--gc-sections \
    -Wl,-e,_start "$OUT"/o/*.o -o "$OUT/suite.elf" 2>/dev/null
arm-none-eabi-objcopy -O binary "$OUT/suite.elf" "$OUT/suite.gba"
# The save kind the core finds by name (the linker drops the suite's own).
python3 -c "
d=open('$OUT/suite.gba','rb').read(); d+=b'\0'*((-len(d))%4)+b'SRAM_V123\0\0\0'; open('$OUT/suite.gba','wb').write(d)"
arm-none-eabi-nm "$OUT/suite.elf" | awk '/ logbuf$/{print "INKBOY_MGBA_LOG=" $1}'
