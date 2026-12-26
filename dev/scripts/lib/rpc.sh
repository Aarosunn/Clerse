rpc() {
  local secs=$1 request_with_id_1=$2
  { set +x; printf '{"id":0,"method":"daemon.version","params":{"key":"%s"}}\n' "$(cat "$CLERSE_SOCKET.key")"; printf '%s\n' "$request_with_id_1"; } |
    socat "-t$secs" - "UNIX-CONNECT:$CLERSE_SOCKET" | jq -c 'select(.id == 1)'
}
