//! What the app's remote computers promise the window and the boxes: keys
//! in OpenSSH's form, a login a box takes, sizes it can hold, and the one
//! image the page offers
use commonty_app_computers::computers::{images, login, openssh_public, system_disk, MIN_DISK};

#[test]
fn a_device_key_reads_as_one_openssh_line() {
    let line = openssh_public(&[7; 32]);
    assert!(line.starts_with("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI"), "{line}");
    assert_eq!(line.split(' ').count(), 2);
    assert_ne!(line, openssh_public(&[8; 32]));
}

#[test]
fn a_login_is_a_plain_linux_user_never_a_system_one() {
    assert_eq!(login("ann"), "ann");
    for taken in ["root", "nobody", "sshd", "admin"] {
        assert_eq!(login(taken), "member", "{taken}");
    }
    assert_eq!(login("systemd-x"), "member");
    assert!(login(&"a".repeat(60)).len() <= 32);
}

#[test]
fn the_system_disk_is_a_quarter_from_8_to_32_gib() {
    assert_eq!(system_disk(MIN_DISK), 8);
    assert_eq!(system_disk(64), 16);
    assert_eq!(system_disk(1000), 32);
    assert!(MIN_DISK >= system_disk(MIN_DISK) + 8);
}

#[test]
fn nixos_is_the_image_offered() {
    let list = images();
    assert_eq!(list.as_array().map(Vec::len), Some(1));
    assert_eq!(list[0]["id"], "nixos");
}
