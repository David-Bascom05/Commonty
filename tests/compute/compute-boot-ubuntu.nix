# compute-boot on Ubuntu's image: the same orders, the same promises
{ inputs, self }: import ./compute-boot.nix { inherit inputs self; os = "ubuntu"; }
