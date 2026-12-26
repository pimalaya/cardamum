# Microsoft Graph, offline: the responder answers graph.microsoft.com
# with fixtures/routes/msgraph.json, reached through `proxy.url` and
# trusted through `tls.cert`. Every request is logged for the comparison.

run mg-check -- -a mg account check
run mg-capability -- -a mg account capability
run mg-ab-list -- -a mg addressbook list
run mg-ab-create -- -a mg addressbook create Friends
run mg-ab-update -- -a mg addressbook update F1 -n "Best friends"
run mg-ab-update-missing -- -a mg addressbook update nope -n Nope
run mg-ab-delete -- -a mg addressbook delete F1
run mg-card-list -- -a mg card list -k F1
run mg-card-list-page -- -a mg card list -k F1 -s 1 -p 2
run mg-card-list-default -- -a mg card list
run mg-card-read -- -a mg card read -k F1 C1
run mg-card-read-missing -- -a mg card read -k F1 nope
run mg-card-search -- -a mg card search jane
run mg-card-add -- -a mg card add -k F1 --full-name "Bob Builder" --email bob@example.org --title Boss
run mg-card-update -- -a mg card update -k F1 C1 --title Chief
run mg-card-delete -- -a mg card delete -k F1 C1
run mg-cf-list -- -a mg msgraph contact-folders list
run mg-cf-list-top -- -a mg msgraph contact-folders list --top 1
run mg-cf-children -- -a mg msgraph contact-folders child-folders F1
run mg-cf-get -- -a mg msgraph contact-folders get F1
run mg-cf-create -- -a mg msgraph contact-folders create Raw
run mg-cf-rename -- -a mg msgraph contact-folders rename F1 Renamed
run mg-cf-delete -- -a mg msgraph contact-folders delete F1
run mg-c-list -- -a mg msgraph contacts list -f F1
run mg-c-list-default -- -a mg msgraph contacts list --top 2 --select displayName,emailAddresses
run mg-c-list-filter -- -a mg msgraph contacts list --filter "startswith(displayName,'J')"
run mg-c-get -- -a mg msgraph contacts get C1
run mg-c-get-missing -- -a mg msgraph contacts get nope
run mg-c-create -- -a mg msgraph contacts create -f F1 '{"displayName":"Raw Contact","givenName":"Raw"}'
run mg-c-create-bad -- -a mg msgraph contacts create '{"displayName":'
run mg-c-update -- -a mg msgraph contacts update C1 '{"jobTitle":"Chief"}'
run mg-c-delete -- -a mg msgraph contacts delete C1
run mg-c-delta -- -a mg msgraph contacts delta -f F1
run mg-c-delta-link -- -a mg msgraph contacts delta --delta-link 'https://graph.microsoft.com/v1.0/me/contactFolders/F1/contacts/delta?$deltatoken=D2'
run mg-c-delta-link-off -- -a mg msgraph contacts delta --delta-link 'https://evil.example.org/v1.0/me/contacts/delta?$deltatoken=D2'
run mg-profile -- -a mg msgraph profile get
run mg-request -- -a mg msgraph request GET /me/contactFolders
run mg-request-post -- -a mg msgraph request POST /me/contactFolders '{"displayName":"Posted"}'
run mg-request-off -- -a mg msgraph request GET https://evil.example.org/v1.0/me
