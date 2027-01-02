#!/usr/bin/env bash
# The stand-in for a C compiler and an archiver (windows-lint.py): writes the
# file it is asked for, empty
while [ $# -gt 0 ]; do
  case $1 in
    -o) shift; : > "$1" ;;
    -Fo* | /Fo*) : > "${1#?Fo}" ;;
    -out:* | -OUT:* | /OUT:* | /out:*) : > "${1#?????}" ;;
    *.a | *.lib) : > "$1" ;;
  esac
  shift
done
