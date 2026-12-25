#!/bin/sh
# Shows what the real `ss` of this machine sees in the form of `netstat -an` on macOS and the BSDs.
# Written after Apple's source, not after a real machine. Every socket, without names.
PATH=/usr/sbin:/usr/bin:/sbin:/bin
echo 'Active Internet connections (including servers)'
echo 'Proto Recv-Q Send-Q  Local Address          Foreign Address        (state)    '
ss -tanH | awk '
function form(text,  at, host) {
  at = match(text, /:[^:]*$/)
  host = substr(text, 1, at - 1)
  gsub(/[][]|::ffff:/, "", host)
  if (host == "0.0.0.0" || host == "::") host = "*"
  return host "." substr(text, at + 1)
}
BEGIN {
  split("LISTEN ESTAB SYN-SENT SYN-RECV FIN-WAIT-1 FIN-WAIT-2 CLOSE-WAIT LAST-ACK CLOSING TIME-WAIT", from)
  split("LISTEN ESTABLISHED SYN_SENT SYN_RCVD FIN_WAIT_1 FIN_WAIT_2 CLOSE_WAIT LAST_ACK CLOSING TIME_WAIT", to)
  for (i in from) state[from[i]] = to[i]
}
{
  protocol = $4 ~ /^\*|::ffff:/ ? "tcp46" : $4 ~ /^\[/ ? "tcp6 " : "tcp4 "
  printf "%s %6d %6d  %-45s %-45s %-11s\n", protocol, $2, $3, form($4), form($5), state[$1]
}'
