# The licences a CD carries in /usr/share/licenses/phai-os, the same on both editions (roles/common.list puts the
# folder on the installed disk too), made fresh each build. Read (`.`) by server/tools/iso-build.sh and
# desktop/tools/iso-build.sh, which set first:
#   root      phai-os's folder        overlay   the edition's iso/overlay
#   edition   server or desktop       die       says why and stops
#
# Phai OS's own: LICENSE (GPL-2.0), GPL-3.0.txt (the "or later", and the text of others' programs under version 3:
# readline, gpg, grub), NOTICE, the written offer for the source (GPL-2.0 section 3) and the commit of this CD.
# parts/: the notices of code and data by others compiled into Phai OS's programs (NOTICE names them): each crate's own
# NOTICE, the Unicode licence of the Thai word list and shaping data, MIT's text, the list of crates.io's crates.
# firmware/: the notices of the makers whose firmware roles/common.list and roles/EDITION.list put on this CD
# (LICENSES/firmware/MAKERS): their licences let the firmware be passed on only with them.
lic="$overlay/usr/share/licenses/phai-os"
rm -rf "$lic"
mkdir -p "$lic/firmware" "$lic/parts"
cp "$root/LICENSE" "$root/NOTICE" "$root/LICENSES/GPL-3.0.txt" "$lic/"
cp "$root/docs/source-offer.txt" "$lic/SOURCE-OFFER.txt"
for f in "$root"/crates/*/NOTICE; do
	c=${f%/NOTICE}
	cp "$f" "$lic/parts/${c##*/}.txt"
done
cp "$root/crates/phai-font/src/thaidict-LICENSE.txt" "$root/crates/phai-font/src/ucd-LICENSE.txt" "$root/LICENSES/MIT.txt" "$root/vendor/CRATES-IO.txt" "$lic/parts/"
commit=$(git -C "$root" rev-parse HEAD)
[ -z "$(git -C "$root" status --porcelain --untracked-files=no -- crates server desktop assets Cargo.toml)" ] || commit="$commit (with changes not yet committed)"
printf '%s\n' "$commit" > "$lic/SOURCE-COMMIT"

makers="$root/LICENSES/firmware"
[ -s "$makers/MAKERS" ] || die "no LICENSES/firmware/MAKERS"
lacking=
for package in $(tr -d '\r' < "$root/roles/common.list" | cat - "$root/roles/$edition.list" | tr -d '\r' | sed -n 's/^firmware  *//p' | sort -u); do
	files=$(tr -d '\r' < "$makers/MAKERS" | sed -n "s/^$package  *//p")
	[ -n "$files" ] || die "$package goes on this CD and LICENSES/firmware/MAKERS does not say whose notice goes with it"
	for f in $files; do
		[ "$f" = beside ] && continue
		if [ -s "$makers/$f" ]; then
			cp "$makers/$f" "$lic/firmware/$f"
		else
			lacking="$lacking $package:$f"
		fi
	done
done
echo ">>> Licences on this CD: $(ls "$lic" | tr '\n' ' ')with $(ls "$lic/parts" | wc -l | tr -d ' ') for parts by others and $(ls "$lic/firmware" | wc -l | tr -d ' ') firmware makers' texts"
if [ -n "$lacking" ]; then
	echo "!!! FIRMWARE NOTICES NOT ON THIS CD (the makers ask for them; LICENSES/firmware lacks the files):"
	for l in $lacking; do echo "!!!   ${l%%:*}: ${l#*:}"; done
fi
