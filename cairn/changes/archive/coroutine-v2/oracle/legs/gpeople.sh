# Google People, offline: the responder answers people.googleapis.com
# with fixtures/routes/gpeople.json, as for Graph.

run gp-check -- -a gp account check
run gp-capability -- -a gp account capability
run gp-ab-list -- -a gp addressbook list
run gp-ab-create -- -a gp addressbook create Friends
run gp-ab-update -- -a gp addressbook update g1 -n "Best friends"
run gp-ab-delete -- -a gp addressbook delete g1
run gp-card-list -- -a gp card list -k g1
run gp-card-list-all -- -a gp card list
run gp-card-list-page -- -a gp card list -s 1 -p 2
run gp-card-read -- -a gp card read c1
run gp-card-read-missing -- -a gp card read nope
run gp-card-search -- -a gp card search jane
run gp-card-add -- -a gp card add --full-name "Bob Builder" --email bob@example.org
run gp-card-update -- -a gp card update c1 --title Chief
run gp-card-delete -- -a gp card delete c1
run gp-cg-list -- -a gp gpeople contact-groups list
run gp-cg-list-page -- -a gp gpeople contact-groups list -s 1
run gp-cg-get -- -a gp gpeople contact-groups get g1
run gp-cg-create -- -a gp gpeople contact-groups create Raw
run gp-cg-update -- -a gp gpeople contact-groups update g1 Renamed
run gp-cg-members -- -a gp gpeople contact-groups members g1 --add people/c1 --remove people/c2
run gp-cg-delete -- -a gp gpeople contact-groups delete g1
run gp-cn-list -- -a gp gpeople connections list
run gp-cn-list-sync -- -a gp gpeople connections list --sync-token S1
run gp-cn-get -- -a gp gpeople connections get c1
run gp-cn-get-missing -- -a gp gpeople connections get nope
run gp-cn-create -- -a gp gpeople connections create '{"names":[{"givenName":"Raw"}]}'
run gp-cn-create-bad -- -a gp gpeople connections create '{"names":'
run gp-cn-update -- -a gp gpeople connections update c1 '{"etag":"%E1","organizations":[{"title":"Chief"}]}'
run gp-cn-delete -- -a gp gpeople connections delete c1
run gp-cn-search -- -a gp gpeople connections search jane -s 5
run gp-oc-list -- -a gp gpeople other-contacts list
run gp-oc-search -- -a gp gpeople other-contacts search ada
run gp-oc-copy -- -a gp gpeople other-contacts copy otherContacts/o1
run gp-profile -- -a gp gpeople profile get
run gp-request -- -a gp gpeople request GET /contactGroups
run gp-request-off -- -a gp gpeople request GET https://evil.example.org/v1/people/me
