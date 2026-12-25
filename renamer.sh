#! /usr/bin/env bash
CWD=$(pwd)
for f in *.jpg; do
    echo "$f"
   if [[ $f =~ ^([0-9]{4}-[0-9]{2}-[0-9]{2}_[0-9]{2}-)([0-9]{2})(-.*)$ ]]; then
      if [[ ${BASH_REMATCH[2]} == [0-9][0,5] ]]; then
           continue
      fi
      printf -v new_mins "%02d" $(( 10#${BASH_REMATCH[2]} - 1 ))
      echo mv "$CWD/$f" "$CWD/${BASH_REMATCH[1]}${new_mins}${BASH_REMATCH[3]}"
   fi
done

# 2026-12-22_08-51-34.jpg
