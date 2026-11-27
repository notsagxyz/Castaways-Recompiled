#!/bin/sh
# Builds the A/B builds for perf_batch.ps1 from the current HEAD: native-build-base, plus one
# native-build-v-<name> per patch in perf_runs/patches/<name>.patch given on the command line.
# Each patch is applied on a clean tree, built, copied out and reverted. A patch that adds native
# registrations needs retranslation; pass it as name:retranslate.
# Usage: sh build_variants.sh xfappend=fifo-xf-append noalloc=enqueue-no-alloc sqrt=native-sqrt:retranslate
set -e
cd "$(dirname "$0")/../.."
ROOT=$(pwd)
build() {
    powershell.exe -NoProfile -Command "Get-Process CastawaysRecompiled -ErrorAction SilentlyContinue | Stop-Process -Force" || true
    cmd.exe //c "$(cygpath -w "$ROOT/build_castaway.bat")" > projects/castaway/variant_build.log 2>&1
    tail -1 projects/castaway/variant_build.log
    grep -q "Build exit code: 0" projects/castaway/variant_build.log
}
copy_to() {
    rm -rf "$1" && mkdir -p "$1" && cp native-build/*.exe native-build/*.dll "$1"/
}
test -z "$(git status --porcelain --untracked-files=no)" || { echo "tree is not clean"; exit 1; }
echo "base: $(git rev-parse --short HEAD)"
build
copy_to native-build-base
for spec in "$@"; do
    name=${spec%%=*}; rest=${spec#*=}; patch=${rest%%:*}; mode=${rest#*:}
    echo "variant $name ($patch)"
    git apply "projects/castaway/perf_runs/patches/$patch.patch"
    [ "$mode" = retranslate ] && sh projects/castaway/retranslate.sh > projects/castaway/retranslate.log 2>&1
    build
    copy_to "native-build-v-$name"
    git checkout -- . && git clean -fdq runtime aurora-main
    [ "$mode" = retranslate ] && sh projects/castaway/retranslate.sh > projects/castaway/retranslate.log 2>&1
done
build
echo "done; native-build is back at HEAD"
