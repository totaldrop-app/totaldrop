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
  *.rpm | *.pkg.tar.zst)
    bsdtar -xf "$pkg_in" -C "$dst_dir"
    # Arch's own metadata (.PKGINFO, .BUILDINFO, .MTREE) records checksums.
    rm -f "$dst_dir/.PKGINFO" "$dst_dir/.BUILDINFO" "$dst_dir/.MTREE" ;;
  *.apk)
    python3 -I -c '
import io, re, sys, tarfile, zlib
data = open(sys.argv[1], "rb").read()
out_payload = sys.argv[2]
pos = 0
streams = []
while pos < len(data):
    d = zlib.decompressobj(16 + zlib.MAX_WBITS)
    plain = d.decompress(data[pos:]) + d.flush()
    assert d.eof, "truncated gzip stream in .apk"
    consumed = len(data) - pos - len(d.unused_data)
    assert consumed > 0, "zero-length gzip stream in .apk"
    streams.append((data[pos:pos + consumed], plain))
    pos += consumed
assert pos == len(data), "trailing bytes after .apk gzip streams"
assert len(streams) == 3, f"expected 3 gzip streams in .apk, got {len(streams)}"
with tarfile.open(fileobj=io.BytesIO(streams[0][1]), mode="r:") as tf:
    members = tf.getmembers()
    assert len(members) == 1 and members[0].isreg(), f"unexpected .SIGN stream members: {[m.name for m in members]}"
    assert re.fullmatch(r"\.SIGN\.RSA(?:256|512)?\.[A-Za-z0-9._-]+\.pub", members[0].name), f"unexpected signature member: {members[0].name}"
with open(out_payload, "wb") as f:
    f.write(streams[1][0])
    f.write(streams[2][0])
' "$pkg_in" "${dst_dir}.apk-payload"
    bsdtar -xf "$pkg_in" -C "$dst_dir"
    # Alpine .apk files carry a leading .SIGN.* stream from the ephemeral
    # build-time signing key; stream 0 was validated above and streams 1+2 are
    # compared byte-for-byte below.
    rm -f "$dst_dir"/.SIGN.* ;;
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
  apk_pkginfo_diff=0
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
    ./.PKGINFO)
      if [ "${pkg%.apk}" != "$pkg" ]; then
        apk_pkginfo_diff=1
      else
        echo "::error::$pkg: $f differs"
        pkg_diff=1
        status=1
      fi ;;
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
  if [ "$apk_pkginfo_diff" -eq 1 ]; then
    # On Alpine, .PKGINFO embeds datahash (SHA-256 of data.tar.gz). Allow only
    # a single valid datahash line to differ when totaldrop-desktop triggered
    # the #256 warning; any other .PKGINFO drift (builddate, packager, size,
    # deps, missing/duplicate datahash) fails.
    dh1=$(grep -cE '^datahash = [0-9a-f]{64}$' "$tmp/1/$pkg/.PKGINFO" || true)
    dh2=$(grep -cE '^datahash = [0-9a-f]{64}$' "$tmp/2/$pkg/.PKGINFO" || true)
    dh1_all=$(grep -c '^datahash = ' "$tmp/1/$pkg/.PKGINFO" || true)
    dh2_all=$(grep -c '^datahash = ' "$tmp/2/$pkg/.PKGINFO" || true)
    grep -v '^datahash = ' "$tmp/1/$pkg/.PKGINFO" > "$tmp/pi1" || true
    grep -v '^datahash = ' "$tmp/2/$pkg/.PKGINFO" > "$tmp/pi2" || true
    if [ "$allowed_diff" -eq 1 ] &&
      [ "$dh1" -eq 1 ] && [ "$dh2" -eq 1 ] &&
      [ "$dh1_all" -eq 1 ] && [ "$dh2_all" -eq 1 ] &&
      cmp -s "$tmp/pi1" "$tmp/pi2"; then
      echo "::warning::$pkg: ./.PKGINFO differs only in datahash due to Qt link order (#256)"
    else
      echo "::error::$pkg: ./.PKGINFO differs"
      diff -u "$tmp/1/$pkg/.PKGINFO" "$tmp/2/$pkg/.PKGINFO" || true
      pkg_diff=1
      status=1
    fi
  fi
  if [ "$pkg_diff" = 0 ] && [ "$allowed_diff" = 0 ]; then
    if [ "${pkg%.apk}" != "$pkg" ]; then
      if ! cmp -s "$tmp/1/$pkg.apk-payload" "$tmp/2/$pkg.apk-payload"; then
        echo "::error::$pkg: .apk control/data gzip streams differ in metadata, compression, or trailing bytes"
        status=1
      fi
    else
      echo "::error::$pkg: archives differ in metadata, compression, or trailing bytes"
      status=1
    fi
  fi
done < "$tmp/pkgs"
exit $status
