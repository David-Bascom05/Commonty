# compute-boot on Debian's image: the same orders, the same promises
{ inputs, self }: import ./compute-boot.nix { inherit inputs self; os = "debian"; }
