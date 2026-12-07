# pimdir: a store seed-pimdir made with the address books `book` and
# `other`, read and queued into, its refusals included. Nothing of the
# pimdir backend moves in this change: this leg holds it still.

F="$ORACLE/fixtures"

run pimdir-status -- -a p pimdir status
run pimdir-ab-list -- -a p addressbook list
run pimdir-ab-create-refused -- -a p addressbook create Nope
run pimdir-card-list -- -a p card list -k book
run pimdir-card-list-missing -- -a p card list -k nope
run pimdir-card-add -- -a p card add -k book --uid queued --full-name "Queued Card"
run pimdir-card-add-file -- -a p card add -k other "$F/max.vcf"
run pimdir-card-read-missing -- -a p card read -k book 42
run pimdir-queue-list -- -a p pimdir queue list
cap PIMDIR_ROW '.rows[0].id // .queue[0].id // .[0].id // empty'
run pimdir-queue-show -- -a p pimdir queue show "${PIMDIR_ROW:-1}"
run pimdir-queue-show-missing -- -a p pimdir queue show 999
run pimdir-queue-cancel -- -a p pimdir queue cancel "${PIMDIR_ROW:-1}" --yes
run pimdir-queue-cancel-missing -- -a p pimdir queue cancel 999 --yes
run pimdir-queue-list-2 -- -a p pimdir queue list
run pimdir-search -- -a p pimdir search max
run pimdir-search-token -- -a p pimdir search --page-token zzz max
run pimdir-count -- -a p pimdir count max
run pimdir-card-search -- -a p card search max
run pimdir-capability -- -a p account capability
run pimdir-check -- -a p account check
