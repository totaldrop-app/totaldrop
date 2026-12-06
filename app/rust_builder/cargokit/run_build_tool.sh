#!/usr/bin/env bash

set -e

BASEDIR=$(cd "$(dirname "$0")" && pwd)
export CARGOKIT_RUN_BUILD_TOOL="$BASEDIR/run_build_tool.sh"
BUILD_TOOL_PKG_DIR="$BASEDIR/build_tool"

mkdir -p "$CARGOKIT_TOOL_TEMP_DIR"

cd "$CARGOKIT_TOOL_TEMP_DIR"

# Stage build_tool with its committed pubspec.lock in the temp folder so
# .dart_tool never pollutes cargokit/ and pub get runs with --enforce-lockfile.

if [[ -z $FLUTTER_ROOT ]]; then # not defined
  DART=dart
else
  DART="$FLUTTER_ROOT/bin/cache/dart-sdk/bin/dart"
fi

cp "$BUILD_TOOL_PKG_DIR/pubspec.yaml" "pubspec.yaml"
cp "$BUILD_TOOL_PKG_DIR/pubspec.lock" "pubspec.lock"
rm -rf lib
ln -s "$BUILD_TOOL_PKG_DIR/lib" lib
mkdir -p "bin"
cp "$BUILD_TOOL_PKG_DIR/bin/build_tool.dart" "bin/build_tool.dart"

# Create alias for `shasum` if it does not exist and `sha1sum` exists
if ! [ -x "$(command -v shasum)" ] && [ -x "$(command -v sha1sum)" ]; then
  shopt -s expand_aliases
  alias shasum="sha1sum"
fi

if [[ "$OSTYPE" == "darwin"* ]]; then
  PACKAGE_HASH=$(ls -lTR "$BUILD_TOOL_PKG_DIR" | shasum)
else
  PACKAGE_HASH=$(ls -lR --full-time "$BUILD_TOOL_PKG_DIR" | shasum)
fi

PACKAGE_HASH_FILE=".package_hash"

if [ -f "$PACKAGE_HASH_FILE" ]; then
    EXISTING_HASH=$(cat "$PACKAGE_HASH_FILE")
    if [ "$PACKAGE_HASH" != "$EXISTING_HASH" ]; then
        rm "$PACKAGE_HASH_FILE"
    fi
fi

# Run pub get with enforced lockfile if needed.
if [ ! -f "$PACKAGE_HASH_FILE" ]; then
    "$DART" pub get --no-precompile --enforce-lockfile
    "$DART" compile kernel bin/build_tool.dart
    echo "$PACKAGE_HASH" > "$PACKAGE_HASH_FILE"
fi

# Rebuild the tool if it was deleted by Android Studio
if [ ! -f "bin/build_tool.dill" ]; then
  "$DART" compile kernel bin/build_tool.dart
fi

set +e

"$DART" bin/build_tool.dill "$@"

exit_code=$?

# 253 means invalid snapshot version.
if [ $exit_code == 253 ]; then
  "$DART" pub get --no-precompile --enforce-lockfile
  "$DART" compile kernel bin/build_tool.dart
  "$DART" bin/build_tool.dill "$@"
  exit_code=$?
fi

exit $exit_code
