# JMAP: a fresh user on the loopback Stalwart, the unified verbs, the
# jmap commands, the `jmap` scheme, the session URL, a wrong password.

F="$ORACLE/fixtures"

run jmap-check -- -a sj account check
run jmap-capability -- -a sj account capability
run jmap-ab-list -- -a sj addressbook list
run jmap-ab-create -- -a sj addressbook create Friends -d "Close ones"
cap JMAP_AB '.id // .addressbook.id // empty'
run jmap-ab-update -- -a sj addressbook update "$JMAP_AB" -n "Best friends"
run jmap-ab-update-missing -- -a sj addressbook update nope -n Nope
run jmap-card-add -- -a sj card add -k "$JMAP_AB" --uid bob --full-name "Bob Builder" --email bob@example.org
cap JMAP_BOB '.id // .card.id // empty'
run jmap-card-add-file -- -a sj card add -k "$JMAP_AB" "$F/max.vcf"
cap JMAP_MAX '.id // .card.id // empty'
run jmap-card-add-broken -- -a sj card add -k "$JMAP_AB" "$F/broken.vcf"
run jmap-card-list -- -a sj card list -k "$JMAP_AB"
run jmap-card-list-page -- -a sj card list -k "$JMAP_AB" -s 1
run jmap-card-list-missing -- -a sj card list -k nope
run jmap-card-read -- -a sj card read -k "$JMAP_AB" "$JMAP_BOB"
run jmap-card-read-missing -- -a sj card read -k "$JMAP_AB" nope
run jmap-card-search -- -a sj card search bob
run jmap-card-update -- -a sj card update -k "$JMAP_AB" "$JMAP_BOB" --title Chief
run jmap-card-update-missing -- -a sj card update -k "$JMAP_AB" nope --title X
run jmap-card-read-updated -- -a sj card read -k "$JMAP_AB" "$JMAP_BOB"
run jmap-card-delete -- -a sj card delete -k "$JMAP_AB" "$JMAP_MAX"
run jmap-card-delete-missing -- -a sj card delete -k "$JMAP_AB" "$JMAP_MAX"
run jmap-session -- -a sj jmap session get
run jmap-abook-get -- -a sj jmap address-book get
cap JMAP_STATE '.state // empty'
run jmap-abook-get-one -- -a sj jmap address-book get "$JMAP_AB"
run jmap-abook-create -- -a sj jmap address-book create Raw -d "Made raw"
cap JMAP_RAW '.id // .created.id // empty'
run jmap-abook-update -- -a sj jmap address-book update "$JMAP_RAW" -n Renamed
run jmap-abook-changes -- -a sj jmap address-book changes "$JMAP_STATE"
run jmap-abook-changes-bad -- -a sj jmap address-book changes nostate
run jmap-cc-query -- -a sj jmap contact-card query -k "$JMAP_AB"
run jmap-cc-query-text -- -a sj jmap contact-card query --text Bob -l 5
run jmap-cc-get -- -a sj jmap contact-card get "$JMAP_BOB"
cap JMAP_CSTATE '.state // empty'
run jmap-cc-create -- -a sj jmap contact-card create -k "$JMAP_RAW" '{"name":{"full":"Raw Card"},"emails":{"e1":{"address":"raw@example.org"}}}'
cap JMAP_RC '.id // .created.id // empty'
run jmap-cc-create-bad -- -a sj jmap contact-card create -k "$JMAP_RAW" '{"nope":'
run jmap-cc-update -- -a sj jmap contact-card update "$JMAP_RC" '{"name/full":"Raw Renamed"}'
run jmap-cc-changes -- -a sj jmap contact-card changes "$JMAP_CSTATE"
run jmap-cc-copy-refused -- -a sj jmap contact-card copy "$JMAP_RC" --from-account nope --to-address-book "$JMAP_AB"
run jmap-cc-destroy -- -a sj jmap contact-card destroy "$JMAP_RC"
run jmap-cc-destroy-missing -- -a sj jmap contact-card destroy "$JMAP_RC"
run jmap-abook-destroy -- -a sj jmap address-book destroy "$JMAP_RAW"
run jmap-request -- -a sj jmap request '{"using":["urn:ietf:params:jmap:core","urn:ietf:params:jmap:contacts"],"methodCalls":[["AddressBook/get",{"properties":["name"]},"0"]]}'
run jmap-request-bad -- -a sj jmap request '{"using":[],"methodCalls":[["Nope/get",{},"0"]]}'
run jmap-ab-delete -- -a sj addressbook delete "$JMAP_AB"
run jmap-scheme-list -- -a sjs addressbook list
run jmap-session-url-list -- -a sjsession addressbook list
run jmap-bad-password -- -a sjbad addressbook list
run jmap-bad-password-check -- -a sjbad account check
