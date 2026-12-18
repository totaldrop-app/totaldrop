#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Install user-level desktop integration for an extracted TotalDrop portable
# desktop bundle into $XDG_DATA_HOME (default ~/.local/share) and ~/.local/bin
# with no root privileges required (#761, #726).
set -eu

nl='
'
cr=$(printf '\r')
case "$0" in
  *"$nl"*|*"$cr"*)
    echo "install-user.sh: installation path must not contain newlines" >&2
    exit 1 ;;
esac
case "${PWD:-}" in
  *"$nl"*|*"$cr"*)
    echo "install-user.sh: installation path must not contain newlines" >&2
    exit 1 ;;
esac

HERE_X=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P && printf x)
HERE=${HERE_X%${nl}x}
case "$HERE" in
  *"$nl"*|*"$cr"*)
    echo "install-user.sh: installation path must not contain newlines" >&2
    exit 1 ;;
esac

[ -x "$HERE/AppRun" ] || { echo "install-user.sh: missing $HERE/AppRun" >&2; exit 1; }
[ -f "$HERE/usr/share/applications/app.totaldrop.TotalDrop.desktop" ] || {
  echo "install-user.sh: missing desktop entry in $HERE" >&2
  exit 1
}

DATA_HOME=${XDG_DATA_HOME:-$HOME/.local/share}
BIN_HOME=${TOTALDROP_BIN_DIR:-$HOME/.local/bin}
ID=app.totaldrop.TotalDrop

active_tmp=""
cleanup() {
  if [ -n "$active_tmp" ]; then
    rm -f -- "$active_tmp"
    active_tmp=""
  fi
}
trap 'cleanup' EXIT
trap 'cleanup; trap - HUP; kill -HUP $$' HUP
trap 'cleanup; trap - INT; kill -INT $$' INT
trap 'cleanup; trap - TERM; kill -TERM $$' TERM

mkdir -p -- \
  "$BIN_HOME" \
  "$DATA_HOME/applications" \
  "$DATA_HOME/icons/hicolor/scalable/apps" \
  "$DATA_HOME/icons/hicolor/symbolic/apps" \
  "$DATA_HOME/kio/servicemenus" \
  "$DATA_HOME/nemo/actions" \
  "$DATA_HOME/nautilus-python/extensions" \
  "$DATA_HOME/Thunar/sendto" \
  "$DATA_HOME/file-manager/actions" \
  "$DATA_HOME/contractor" \
  "$DATA_HOME/caja-python/extensions"

# Symlink both the desktop launcher and the CLI into ~/.local/bin,
# refusing pre-existing real directories.
for bin_link in "$BIN_HOME/totaldrop-desktop" "$BIN_HOME/totaldrop"; do
  if [ -d "$bin_link" ] && [ ! -L "$bin_link" ]; then
    echo "install-user.sh: refusing to overwrite directory: $bin_link" >&2
    exit 1
  fi
done
ln -snf -- "$HERE/AppRun" "$BIN_HOME/totaldrop-desktop"
ln -snf -- "$HERE/totaldrop" "$BIN_HOME/totaldrop"

# Escape an executable path for a FreeDesktop .desktop Exec="..." value:
# first for Exec quoting (\", \`, \$, \\) and field codes (%%), then for
# desktop string unescaping (\\, \t).
escape_desktop_exec() {
  TD_RAW="$1" awk '
    BEGIN {
      s = ENVIRON["TD_RAW"]
      out = "\""
      for (i = 1; i <= length(s); i++) {
        c = substr(s, i, 1)
        if (c == "\\")      out = out "\\\\\\\\"
        else if (c == "\"") out = out "\\\\\""
        else if (c == "`")  out = out "\\\\`"
        else if (c == "$")  out = out "\\\\$"
        else if (c == "%")  out = out "%%"
        else if (c == "\t") out = out "\\t"
        else                out = out c
      }
      printf "%s\"", out
    }
  '
}

# Escape a path for a single item in a GLib GKeyFile string list (such as
# Nemo Dependencies=...;): escape backslashes, semicolons, and tabs.
escape_gkeyfile_list_item() {
  TD_RAW="$1" awk '
    BEGIN {
      s = ENVIRON["TD_RAW"]
      out = ""
      for (i = 1; i <= length(s); i++) {
        c = substr(s, i, 1)
        if (c == "\\")      out = out "\\\\"
        else if (c == ";")  out = out "\\;"
        else if (c == "\t") out = out "\\t"
        else                out = out c
      }
      printf "%s", out
    }
  '
}

# Atomically replace $dst (including a pre-existing symlink-to-file or
# symlink-to-directory) with $tmp at mode 0644, refusing real directories.
place_file() {
  p_tmp=$1 p_dst=$2
  if [ -d "$p_dst" ] && [ ! -L "$p_dst" ]; then
    echo "install-user.sh: refusing to overwrite directory: $p_dst" >&2
    exit 1
  fi
  chmod 0644 -- "$p_tmp"
  if ! mv -fT -- "$p_tmp" "$p_dst" 2>/dev/null; then
    # BusyBox mv -T rejects a symlink-to-directory; unlink the symlink
    # first, re-check that dst is not a real directory, and retry.
    if [ -L "$p_dst" ]; then
      rm -f -- "$p_dst"
    fi
    if [ -d "$p_dst" ] && [ ! -L "$p_dst" ]; then
      echo "install-user.sh: refusing to overwrite directory: $p_dst" >&2
      exit 1
    fi
    mv -fT -- "$p_tmp" "$p_dst" 2>/dev/null || mv -f -- "$p_tmp" "$p_dst"
  fi
  active_tmp=""
}

# Copy a regular file via a sibling temporary file and place_file so
# pre-existing symlinks (to files or directories) are replaced safely.
install_regular_file() {
  i_src=$1 i_dst=$2
  dst_dir=$(dirname -- "$i_dst")
  mkdir -p -- "$dst_dir"
  case "$dst_dir" in
    -*) tmp_dir="./$dst_dir" ;;
    *)  tmp_dir="$dst_dir" ;;
  esac
  active_tmp=$(mktemp "$tmp_dir/.totaldrop.XXXXXX")
  cat < "$i_src" > "$active_tmp"
  place_file "$active_tmp" "$i_dst"
}

# Rewrite Exec=totaldrop-desktop (and optionally Nemo Dependencies=) via a
# sibling temporary file and place_file so pre-existing symlinks (to files
# or directories) at $dst are replaced rather than followed or truncated.
rewrite_desktop_exec() {
  r_src=$1 r_dst=$2 r_exec=$3 r_dep=${4:-}
  dst_dir=$(dirname -- "$r_dst")
  mkdir -p -- "$dst_dir"
  case "$dst_dir" in
    -*) tmp_dir="./$dst_dir" ;;
    *)  tmp_dir="$dst_dir" ;;
  esac
  active_tmp=$(mktemp "$tmp_dir/.totaldrop.XXXXXX")
  TD_EXEC_QUOTED="$r_exec" TD_DEP_ESCAPED="$r_dep" awk '
    BEGIN {
      eq = ENVIRON["TD_EXEC_QUOTED"]
      dep = ENVIRON["TD_DEP_ESCAPED"]
    }
    /^Exec=totaldrop-desktop([[:space:]]|$)/ {
      rest = substr($0, length("Exec=totaldrop-desktop") + 1)
      print "Exec=" eq rest
      next
    }
    dep != "" && /^Dependencies=totaldrop-desktop;$/ {
      print "Dependencies=" dep ";"
      next
    }
    { print }
  ' < "$r_src" > "$active_tmp"
  place_file "$active_tmp" "$r_dst"
}

exec_quoted=$(escape_desktop_exec "$HERE/AppRun")
dep_escaped=$(escape_gkeyfile_list_item "$HERE/AppRun")
rewrite_desktop_exec \
  "$HERE/usr/share/applications/$ID.desktop" \
  "$DATA_HOME/applications/$ID.desktop" \
  "$exec_quoted"

install_regular_file \
  "$HERE/usr/share/icons/hicolor/scalable/apps/$ID.svg" \
  "$DATA_HOME/icons/hicolor/scalable/apps/$ID.svg"
install_regular_file \
  "$HERE/usr/share/icons/hicolor/symbolic/apps/$ID-symbolic.svg" \
  "$DATA_HOME/icons/hicolor/symbolic/apps/$ID-symbolic.svg"

if [ -f "$HERE/usr/share/kio/servicemenus/$ID.send.desktop" ]; then
  rewrite_desktop_exec \
    "$HERE/usr/share/kio/servicemenus/$ID.send.desktop" \
    "$DATA_HOME/kio/servicemenus/$ID.send.desktop" \
    "$exec_quoted"
fi
if [ -f "$HERE/usr/share/nemo/actions/$ID.nemo_action" ]; then
  rewrite_desktop_exec \
    "$HERE/usr/share/nemo/actions/$ID.nemo_action" \
    "$DATA_HOME/nemo/actions/$ID.nemo_action" \
    "$exec_quoted" \
    "$dep_escaped"
fi
if [ -f "$HERE/usr/share/nautilus-python/extensions/totaldrop_nautilus.py" ]; then
  install_regular_file \
    "$HERE/usr/share/nautilus-python/extensions/totaldrop_nautilus.py" \
    "$DATA_HOME/nautilus-python/extensions/totaldrop_nautilus.py"
fi
if [ -f "$HERE/usr/share/Thunar/sendto/$ID.thunar-sendto.desktop" ]; then
  rewrite_desktop_exec \
    "$HERE/usr/share/Thunar/sendto/$ID.thunar-sendto.desktop" \
    "$DATA_HOME/Thunar/sendto/$ID.thunar-sendto.desktop" \
    "$exec_quoted"
fi
if [ -f "$HERE/usr/share/file-manager/actions/$ID.pcmanfm-action.desktop" ]; then
  rewrite_desktop_exec \
    "$HERE/usr/share/file-manager/actions/$ID.pcmanfm-action.desktop" \
    "$DATA_HOME/file-manager/actions/$ID.pcmanfm-action.desktop" \
    "$exec_quoted"
fi
if [ -f "$HERE/usr/share/contractor/$ID.contract" ]; then
  rewrite_desktop_exec \
    "$HERE/usr/share/contractor/$ID.contract" \
    "$DATA_HOME/contractor/$ID.contract" \
    "$exec_quoted"
fi
if [ -f "$HERE/usr/share/caja-python/extensions/totaldrop_caja.py" ]; then
  install_regular_file \
    "$HERE/usr/share/caja-python/extensions/totaldrop_caja.py" \
    "$DATA_HOME/caja-python/extensions/totaldrop_caja.py"
fi

case "$DATA_HOME" in
  -*) cache_data_home="./$DATA_HOME" ;;
  *)  cache_data_home="$DATA_HOME" ;;
esac
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$cache_data_home/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f "$cache_data_home/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed TotalDrop user shortcuts into $DATA_HOME and $BIN_HOME."
