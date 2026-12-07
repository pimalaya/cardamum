# Sessions: a piped REPL and an MCP exchange, over vdir and over JMAP,
# where one connection serves several commands.

printf '%s\n' \
    'addressbook list' \
    'card list -k book' \
    'card read -k book jane' \
    'card read -k book nobody' \
    '--json card search doe' \
    'addressbook create Repl --id repl' \
    'card add -k repl --uid repl --full-name "From Repl"' \
    'card list -k repl' \
    'repl' \
    'card add -i -k book' \
    > "$WORK/repl-vdir.txt"
run_in session-repl-vdir "$WORK/repl-vdir.txt" -a v repl

printf '%s\n' \
    'addressbook list' \
    'card list -k b' \
    'card add -k b --uid replj --full-name "From Repl"' \
    'card search repl' \
    'jmap session get' \
    'card list -k nope' \
    'addressbook list' \
    > "$WORK/repl-jmap.txt"
run_in session-repl-jmap "$WORK/repl-jmap.txt" --json -a sj repl

mcp_init='{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"oracle","version":"0"}}}'
mcp_ready='{"jsonrpc":"2.0","method":"notifications/initialized"}'
mcp_call() {
    printf '{"jsonrpc":"2.0","id":%s,"method":"tools/call","params":{"name":"%s","arguments":%s}}\n' "$1" "$2" "$3"
}
{
    echo "$mcp_init"
    echo "$mcp_ready"
    echo '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
    mcp_call 2 addressbook_list '{}'
    mcp_call 3 card_list '{"addressbook":"book"}'
    mcp_call 4 card_read '{"addressbook":"book","id":"jane"}'
    mcp_call 5 card_read '{"addressbook":"book","id":"nobody"}'
    mcp_call 6 card_search '{"query":["doe"]}'
} > "$WORK/mcp-vdir.jsonl"
run_in session-mcp-vdir "$WORK/mcp-vdir.jsonl" -a v mcp

{
    echo "$mcp_init"
    echo "$mcp_ready"
    mcp_call 1 addressbook_list '{}'
    mcp_call 2 card_list '{"addressbook":"b"}'
    mcp_call 3 card_search '{"query":["repl"]}'
    mcp_call 4 card_list '{"addressbook":"nope"}'
} > "$WORK/mcp-jmap.jsonl"
run_in session-mcp-jmap "$WORK/mcp-jmap.jsonl" -a sj mcp
