rpc_lib=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

rpc() {
  local secs=$1 request_with_id_1=$2
  { set +x; printf '{"id":0,"method":"daemon.version","params":{"key":%s}}\n' "$(python3 "$rpc_lib/window_key.py" "$CLERSE_SOCKET")"; printf '%s\n' "$request_with_id_1"; } |
    socat "-t$secs" - "UNIX-CONNECT:$CLERSE_SOCKET" | jq -c 'select(.id == 1)'
}
