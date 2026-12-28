# Which revision a ready image was built from, for the image builder
# (images.nix) and the check at boot: `built <os>` notes it beside the link in
# $dir, `unpinned <os>` takes the link away unless it is of revision $rev. No
# link is no image to the control agent and the compute service, so nothing new
# is placed on it; the computers made before run from their own copy.
''
  built() {
    echo "$rev $(readlink "$dir/$1.qcow2")" > "$dir/$1.from.new"
    mv "$dir/$1.from.new" "$dir/$1.from"
  }
  # whether it was taken away now
  unpinned() {
    [ -L "$dir/$1.qcow2" ] || return 1
    # the link too: a release gone back to builds its own and notes nothing
    [ "$(cat "$dir/$1.from" 2>/dev/null)" != "$rev $(readlink "$dir/$1.qcow2")" ] || return 1
    unlink "$dir/$1.qcow2"
  }
''
