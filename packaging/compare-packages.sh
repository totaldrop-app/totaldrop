#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Compares the packages of two builds of the same commit (#252).
#
#   packaging/compare-packages.sh FIRST_DIR SECOND_DIR
#
# Identical packages pass. Otherwise the files inside the packages are
# compared one by one, and every difference fails, with one exception: the
# desktop binary may differ only in the order cxx-qt links the Qt libraries
# (#256). For it, the read-only data (which holds the Qt resources), the set
# of linked libraries and the size of the code must still be the same; the
# difference is then reported as a warning. The package metadata records the
# binary's checksum, so it is not compared once the binary differs.
set -eu

a=$1 b=$2
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

(cd "$a" && sha256sum -- *) > "$tmp/first.sums"
(cd "$b" && sha256sum -- *) > "$tmp/second.sums"
cat "$tmp/first.sums"
if cmp -s "$tmp/first.sums" "$tmp/second.sums"; then
  echo "identical"
  exit 0
fi

names() { sed 's/^[0-9a-f]*  //' "$1"; }
if [ "$(names "$tmp/first.sums")" != "$(names "$tmp/second.sums")" ]; then
  echo "::error::the two builds made different packages"
  diff "$tmp/first.sums" "$tmp/second.sums" || true
  exit 1
fi

extract() { # package, folder
  pkg_in=$1 dst_dir=$2
  mkdir -p "$dst_dir"
  case $pkg_in in
  *.deb) dpkg-deb -x "$pkg_in" "$dst_dir" ;;
  *.rpm | *.pkg.tar.zst) bsdtar -xf "$pkg_in" -C "$dst_dir" ;;
  *.tar.gz) tar -xzpf "$pkg_in" -C "$dst_dir" ;;
  *.AppImage)
    bounds=$(python3 -I -c 'import struct,sys
f=open(sys.argv[1],"rb"); h=f.read(64); assert h[:4]==b"\x7fELF"
c=h[4]; e="<" if h[5]==1 else ">"
shoff,shent,shnum=(struct.unpack(e+"IHH",h[32:36]+h[46:50]) if c==1 else struct.unpack(e+"QHH",h[40:48]+h[58:62]))
off=shoff+shent*shnum; f.seek(off); sb=f.read(96); assert len(sb)==96 and sb[:4]==b"hsqs"
bytes_used=struct.unpack("<Q",sb[40:48])[0]
assert bytes_used>=96
padded=(bytes_used+4095)&~4095
f.seek(off+bytes_used); slack=f.read(padded-bytes_used)
assert slack==b"\x00"*(padded-bytes_used), "non-zero or truncated SquashFS padding bytes"
print(off, off+padded)' "$pkg_in")
    off=${bounds%% *}
    end=${bounds#* }
    head -c "$off" "$pkg_in" > "$dst_dir/.appimage-runtime"
    tail -c "+$((end + 1))" "$pkg_in" > "$dst_dir/.appimage-tail"
    unsquashfs -o "$off" -d "$dst_dir/squashfs-root" "$pkg_in" >/dev/null ;;
  *) echo "::error::unknown package type: $pkg_in"; exit 1 ;;
  esac
  # Arch's own metadata (.PKGINFO, .BUILDINFO, .MTREE) records checksums.
  rm -f "$dst_dir/.PKGINFO" "$dst_dir/.BUILDINFO" "$dst_dir/.MTREE"
}

entry_type() {
  if [ -L "$1" ]; then
    echo symlink
  elif [ -d "$1" ]; then
    echo dir
  elif [ -f "$1" ]; then
    echo file
  else
    echo other
  fi
}

section() { # binary, section, output
  objcopy -O binary --only-section="$2" "$1" "$3"
}

needed() {
  readelf -dW "$1" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' | sort
}

text_size() {
  readelf -SW "$1" | awk '$2 == ".text" { print $6 }'
}

# Defined symbol sizes, types, and names (excluding raw addresses, which shift
# when cxx-qt links the Qt libraries in a different order; #256, #770).
# On stripped PIE release binaries `.symtab` is absent so `readelf -sW` covers
# `.dynsym` (paired with exact `.rodata`, `.data`, `.init_array`, `NEEDED`,
# and `.text` size checks below).
symbols() {
  readelf -sW "$1" | awk 'NR > 3 && $7 != "UND" && $8 != "" { print $3, $4, $5, $8 }' | sort
}

status=0
names "$tmp/first.sums" > "$tmp/pkgs"
while IFS= read -r pkg; do
  cmp -s "$a/$pkg" "$b/$pkg" && continue
  extract "$a/$pkg" "$tmp/1/$pkg"
  extract "$b/$pkg" "$tmp/2/$pkg"
  (cd "$tmp/1/$pkg" && find . | sort) > "$tmp/files1"
  (cd "$tmp/2/$pkg" && find . | sort) > "$tmp/files2"
  if ! diff "$tmp/files1" "$tmp/files2"; then
    echo "::error::$pkg: the two builds hold different files"
    status=1
    continue
  fi
  pkg_diff=0
  allowed_diff=0
  while IFS= read -r f; do
    one=$tmp/1/$pkg/$f two=$tmp/2/$pkg/$f
    t1=$(entry_type "$one")
    t2=$(entry_type "$two")
    if [ "$t1" != "$t2" ]; then
      echo "::error::$pkg: $f type differs ($t1 vs $t2)"
      pkg_diff=1
      status=1
      continue
    fi
    if [ "$t1" = symlink ]; then
      if [ "$(readlink -- "$one")" != "$(readlink -- "$two")" ]; then
        echo "::error::$pkg: $f symlink target differs"
        pkg_diff=1
        status=1
      fi
      continue
    fi
    m1=$(stat -c '%a' -- "$one")
    m2=$(stat -c '%a' -- "$two")
    if [ "$m1" != "$m2" ]; then
      echo "::error::$pkg: $f permissions differ ($m1 vs $m2)"
      pkg_diff=1
      status=1
    fi
    [ "$t1" = file ] || continue
    cmp -s -- "$one" "$two" && continue
    case $f in
    */usr/bin/totaldrop-desktop)
      section "$one" .rodata "$tmp/ro1"
      section "$two" .rodata "$tmp/ro2"
      section "$one" .data "$tmp/data1"
      section "$two" .data "$tmp/data2"
      section "$one" .init_array "$tmp/init1"
      section "$two" .init_array "$tmp/init2"
      symbols "$one" > "$tmp/sym1"
      symbols "$two" > "$tmp/sym2"
      if cmp -s "$tmp/ro1" "$tmp/ro2" &&
        cmp -s "$tmp/data1" "$tmp/data2" &&
        cmp -s "$tmp/init1" "$tmp/init2" &&
        cmp -s "$tmp/sym1" "$tmp/sym2" &&
        [ "$(needed "$one")" = "$(needed "$two")" ] &&
        [ "$(text_size "$one")" = "$(text_size "$two")" ]; then
        echo "::warning::$pkg: $f differs only in the Qt link order (#256)"
        allowed_diff=1
      else
        echo "::error::$pkg: $f differs beyond the Qt link order (#256)"
        pkg_diff=1
        status=1
      fi ;;
    *)
      echo "::error::$pkg: $f differs"
      pkg_diff=1
      status=1 ;;
    esac
  done < "$tmp/files1"
  if [ "$pkg_diff" = 0 ] && [ "$allowed_diff" = 0 ]; then
    echo "::error::$pkg: archives differ in metadata, compression, or trailing bytes"
    status=1
  fi
done < "$tmp/pkgs"
exit $status
