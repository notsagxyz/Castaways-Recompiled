#!/bin/sh
# Re-run the translator for Castaway after changing runtime hook registrations.
set -e
cd "$(dirname "$0")/../.."
export RECOMP_CASTAWAY_DOL="${RECOMP_CASTAWAY_DOL:-E:/SimsPort/Castaway/orig/R42P69/sys/main.dol}" DOTNET_ROLL_FORWARD=Major
T=translator/src/Translator.Cli/bin/Release/net8.0/Translator.Cli.dll
P=projects/castaway/manifest.yml
dotnet $T translate-recursive 0x8000403C --project $P --prune-stale
dotnet $T generate-data-init --project $P
dotnet $T emit-build-shards --project $P --base-metadata build/castaway/translation_metadata.json \
  --base-functions-dir build/castaway/functions --native-source-dir runtime/src --out build/castaway/build_shards
