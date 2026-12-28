# There and back with a stored site (back.py): the machines of whole.nix, whose
# boxes start on the release before (flake.nix, released) and have this release
# at /etc/next. Only this release's boxes know sites.
{ inputs, self }: import ./whole.nix { inherit inputs self; older = true; }
