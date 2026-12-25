#!/bin/sh
# Shows what the real `ss` of this machine sees in the form of `lsof -FpcftnT`. Without sshd, which
# belongs to root on a real server, and lsof shows only the programs of the user.
PATH=/usr/sbin:/usr/bin:/sbin:/bin
ss -ltnpH | awk '
match($0, /users:\(\("[^"]*",pid=[0-9]+/) && !/"sshd/ {
  split(substr($0, RSTART, RLENGTH), part, "\"")
  is_v6 = $4 ~ /^[[*]/
  name = $4
  sub(/^(0\.0\.0\.0|\[::\]):/, "*:", name)
  print "p" substr(part[3], 6) "\nc" part[2] "\nf3\nt" (is_v6 ? "IPv6" : "IPv4") "\nn" name "\nTST=LISTEN"
  found = 1
}
END { exit !found }'
