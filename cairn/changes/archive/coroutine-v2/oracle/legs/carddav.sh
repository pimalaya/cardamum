# CardDAV: a fresh user on the loopback Stalwart (discovered, then by its
# home) and on Radicale, the unified verbs, the carddav commands, a
# refused redirect, a wrong password, a missing card, a failed If-Match
# and a duplicate.

F="$ORACLE/fixtures"

for a in sd rd; do
    run cd-$a-check -- -a $a account check
    run cd-$a-discover -- -a $a carddav discover
    run cd-$a-mkcol -- -a $a carddav mkcol oracle -n Oracle -d "Oracle book" -C "#112233"
    run cd-$a-mkcol-dup -- -a $a carddav mkcol oracle
    run cd-$a-ab-list -- -a $a addressbook list
    run cd-$a-propfind -- -a $a carddav propfind
    run cd-$a-proppatch -- -a $a carddav proppatch oracle -n Renamed -d "" -C "#332211"
    run cd-$a-ab-update -- -a $a addressbook update oracle -n "Renamed again"
    run cd-$a-ab-create -- -a $a addressbook create Unified --id unified
    run cd-$a-card-add -- -a $a card add -k oracle --uid bob --full-name "Bob Builder" --email bob@example.org
    cap CD_BOB '.id // .card.id // empty'
    run cd-$a-card-add-file -- -a $a card add -k oracle "$F/max.vcf"
    cap CD_MAX '.id // .card.id // empty'
    run cd-$a-card-add-dup -- -a $a card add -k oracle "$F/max.vcf"
    run cd-$a-card-add-broken -- -a $a card add -k oracle "$F/broken.vcf"
    run cd-$a-card-list -- -a $a card list -k oracle
    run cd-$a-card-list-page -- -a $a card list -k oracle -s 1
    run cd-$a-card-list-missing -- -a $a card list -k nope
    run cd-$a-card-read -- -a $a card read -k oracle "$CD_BOB"
    run cd-$a-card-read-missing -- -a $a card read -k oracle nope
    run cd-$a-card-search -- -a $a card search bob
    run cd-$a-card-update -- -a $a card update -k oracle "$CD_BOB" --title Chief
    run cd-$a-card-update-ifmatch -- -a $a card update -k oracle "$CD_BOB" --if-match '"stale"' --title X
    run cd-$a-propfind-book -- -a $a carddav propfind oracle
    run cd-$a-get -- -a $a carddav get oracle "$CD_BOB"
    cap CD_ETAG '.etag // empty'
    run cd-$a-get-missing -- -a $a carddav get oracle nope.vcf
    run cd-$a-put -- -a $a carddav put oracle raw.vcf "$F/raw.vcf" --if-none-match '*'
    run cd-$a-put-exists -- -a $a carddav put oracle raw.vcf "$F/raw.vcf" --if-none-match '*'
    run cd-$a-put-stale -- -a $a carddav put oracle "$CD_BOB" "$F/max.vcf" --if-match '"stale"'
    run cd-$a-query -- -a $a carddav report query oracle --match FN contains bob
    run cd-$a-query-defined -- -a $a carddav report query oracle --defined EMAIL --limit 5
    run cd-$a-multiget -- -a $a carddav report multiget oracle "$CD_BOB" raw.vcf nope.vcf
    run cd-$a-sync -- -a $a carddav report sync oracle
    cap CD_TOKEN '.syncToken // .sync_token // empty'
    run cd-$a-sync-token -- -a $a carddav report sync oracle --sync-token "$CD_TOKEN"
    run cd-$a-sync-bad-token -- -a $a carddav report sync oracle --sync-token http://example.org/nope
    run cd-$a-sync-fallback -- -a $a carddav report sync oracle --fallback
    run cd-$a-raw -- -a $a carddav report raw oracle '<C:addressbook-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav"><D:prop><D:getetag/></D:prop></C:addressbook-query>'
    run cd-$a-raw-bad -- -a $a carddav report raw oracle '<nope'
    run cd-$a-delete-stale -- -a $a carddav delete oracle raw.vcf --if-match '"stale"'
    run cd-$a-delete -- -a $a carddav delete oracle raw.vcf
    run cd-$a-delete-missing -- -a $a carddav delete oracle raw.vcf
    run cd-$a-card-delete -- -a $a card delete -k oracle "$CD_MAX"
    run cd-$a-card-delete-missing -- -a $a card delete -k oracle "$CD_MAX"
    run cd-$a-ab-delete -- -a $a addressbook delete unified
    run cd-$a-rmcol -- -a $a carddav rmcol oracle
    run cd-$a-rmcol-missing -- -a $a carddav rmcol oracle
done

run cd-home-list -- -a sdhome addressbook list
run cd-bare-list -- -a sdbare addressbook list
run cd-bare-discover -- -a sdbare carddav discover
run cd-bad-password -- -a sdbad addressbook list
run cd-bad-password-check -- -a sdbad account check
