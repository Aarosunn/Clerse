window_key() {
  local key=$CLERSE_SOCKET.key
  [ -f "$key" ] && [ ! -L "$key" ] && head -c 1024 "$key"
}

rpc() {
  local secs=$1 request_with_id_1=$2
  { set +x; printf '{"id":0,"method":"daemon.version","params":{"key":"%s"}}\n' "$(window_key)"; printf '%s\n' "$request_with_id_1"; } |
    socat "-t$secs" - "UNIX-CONNECT:$CLERSE_SOCKET" | jq -c 'if .id == 0 then (.result.put_aside // empty | "the old database is now \(.)\n" | stderr | empty) else select(.id == 1) end'
}
