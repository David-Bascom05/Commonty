# The owner's site beside Git under one domain (owner.py): the machines of
# whole.nix, with sites for the fleet's owner only and Git on both boxes.
{ inputs, self }: import ./whole.nix { inherit inputs self; ownerOnly = true; }
