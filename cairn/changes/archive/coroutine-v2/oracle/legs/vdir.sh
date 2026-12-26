# vdir: the unified verbs, the vdir commands and their refusals over a
# scratch tree, then the tree itself.

F="$ORACLE/fixtures"

run vdir-account-list -- account list
run vdir-account-check -- account check
run vdir-account-capability -- account capability
run vdir-ab-list -- addressbook list
run vdir-ab-create -- addressbook create Friends --id friends -d "Close ones" -C "#123456"
run vdir-ab-create-dup -- addressbook create Friends --id friends
run vdir-ab-update -- addressbook update friends -n "Best friends" -d "" -C "#654321"
run vdir-ab-update-missing -- addressbook update nope -n Nope
run vdir-ab-list-2 -- addressbook list
run vdir-card-list -- card list
run vdir-card-list-page -- card list -k book -s 1 -p 2
run vdir-card-list-missing -- card list -k nope
run vdir-card-read -- card read -k book jane
run vdir-card-read-v3 -- card read -k book john
run vdir-card-read-missing -- card read -k book nobody
run vdir-card-search -- card search doe
run vdir-card-search-email -- card search email:example.com
run vdir-card-search-relevance -- card search --sort relevance j
run vdir-card-search-refused -- card search label:x
run vdir-card-build -- card build --uid built --full-name "Built Card" --email work:b@example.org --title Boss
run vdir-card-build-v3 -- card build --uid built3 --full-name "Old Card" --vcard-version 3.0
run vdir-card-add-flags -- card add -k friends --uid bob --full-name "Bob Builder" --email bob@example.org --organization Acme --birthday 19800102
cap VDIR_BOB .id
run vdir-card-add-file -- card add -k friends "$F/max.vcf"
cap VDIR_MAX .id
run vdir-card-add-broken -- card add -k friends "$F/broken.vcf"
run vdir-card-add-dup -- card add -k friends "$F/max.vcf"
run_in vdir-card-add-composer /dev/null card add -k friends -i --uid composed --full-name "To Compose"
run vdir-card-add-composer-json -- card add -k friends -i --uid composed --full-name "To Compose"
run vdir-card-update -- card update -k friends "$VDIR_BOB" --title Chief --nickname Bobby
run vdir-card-update-missing -- card update -k friends nobody --title X
run vdir-card-read-updated -- card read -k friends "$VDIR_BOB"
run vdir-card-delete -- card delete -k friends "$VDIR_MAX"
run vdir-card-delete-missing -- card delete -k friends "$VDIR_MAX"
run vdir-coll-list -- vdir list
run vdir-coll-create -- vdir create scratch
run vdir-coll-rename -- vdir rename scratch scratched
run vdir-item-add -- vdir item add scratched "$F/max.vcf"
run vdir-item-add-ics -- vdir item add work "$F/../fixtures/vdir/work/ev1.ics"
run vdir-item-list -- vdir item list work
run vdir-item-get -- vdir item get book jane
run vdir-item-get-missing -- vdir item get book nobody
run vdir-item-update -- vdir item update book ada "$F/max.vcf"
run vdir-item-copy -- vdir item copy book work jane
run vdir-item-move -- vdir item move book work john
run vdir-item-delete -- vdir item delete work jane
run vdir-coll-delete -- vdir delete scratched
run vdir-coll-delete-missing -- vdir delete scratched
run vdir-ab-delete -- addressbook delete friends
run vdir-backend-refused -- -b jmap card list
chmod 000 "$WORK/vdir/work/acme.vcf"
run vdir-card-list-unreadable -- card list -k work
run vdir-card-read-unreadable -- card read -k work acme
run vdir-item-get-unreadable -- vdir item get work acme
chmod 644 "$WORK/vdir/work/acme.vcf"
chmod 000 "$WORK/vdir/work"
run vdir-ab-list-unreadable -- addressbook list
run vdir-card-list-unreadable-dir -- card list -k work
run vdir-item-list-unreadable-dir -- vdir item list work
chmod 755 "$WORK/vdir/work"
tree vdir-tree "$WORK/vdir"
