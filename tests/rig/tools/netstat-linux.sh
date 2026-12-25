#!/bin/sh
# Shows what the real `ss` of this machine sees in the form of net-tools on Linux, which does not
# say whether a socket for IPv6 takes IPv4 too.
PATH=/usr/sbin:/usr/bin:/sbin:/bin
case $1 in
-l*) sockets=-ltnpH ;;
*) sockets=-tanH ;;
esac
echo 'Active Internet connections'
echo 'Proto Recv-Q Send-Q Local Address           Foreign Address         State       PID/Program name    '
ss $sockets | awk '
function form(text) {
  gsub(/[][]|::ffff:/, "", text)
  sub(/^\*/, "::", text)
  return text
}
{
  state = $1 == "ESTAB" ? "ESTABLISHED" : $1
  gsub(/-/, "_", state)
  sub(/WAIT_/, "WAIT", state)
  program = "-"
  if (match($0, /users:\(\("[^"]*",pid=[0-9]+/)) {
    split(substr($0, RSTART, RLENGTH), part, "\"")
    program = substr(part[3], 6) "/" part[2]
  }
  protocol = $4 ~ /^[[*]/ ? "tcp6" : "tcp "
  printf "%s  %6d %6d %-23s %-23s %-11s %-20s\n", protocol, $2, $3, form($4), form($5), state, substr(program, 1, 19)
}'
