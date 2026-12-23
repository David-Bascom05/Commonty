use commonty_control_worker::compute::IMAGES;

#[test]
fn the_images_are_the_librarys() {
    let lib = commonty_ci_workflow::library::fleet_entries();
    for (id, os) in IMAGES {
        let e = lib.iter().find(|e| e.id() == *id).expect("a fleet image");
        assert!(e.uses.contains(&commonty_ci_workflow::library::Use::Computers));
        assert_eq!(e.newest().unwrap().os.word(), *os);
    }
}
