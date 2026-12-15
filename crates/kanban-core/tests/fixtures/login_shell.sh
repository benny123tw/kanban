#!/bin/sh
# Stands in for a login shell. A test links to this file and writes `startup` next to the link. It never
# writes a script of its own: on Linux, starting one that another thread's child still has open for
# writing fails with ETXTBSY.
. "${0%/*}/startup"
eval "$2"
