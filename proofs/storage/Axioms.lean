import Storage

/-! Run `lake env lean Axioms.lean`: every theorem below must depend only on `propext`,
`Classical.choice` and `Quot.sound` (no `sorryAx`, no added axioms). -/

#print axioms Storage.RS.decode_encode
#print axioms Storage.durability_distinct
#print axioms Storage.survivesLevelLosses_of_spread
#print axioms Storage.rebuild_after_failures
#print axioms Storage.rebuild_after_domain_failures
#print axioms Storage.Repair.step_liveCount_mono
#print axioms Storage.Repair.step_spare_mono
#print axioms Storage.Repair.at_most_one_committer
#print axioms Storage.Repair.no_duplicate_rebuild
#print axioms Storage.Repair.exactly_one_repairer
#print axioms Storage.Repair.divergent_views_two_repairers
#print axioms Storage.Repair.repair_finishes
#print axioms Storage.Migration.migration_safe
#print axioms Storage.Migration.early_drop_unsafe
#print axioms Storage.GC.sweep_safe
#print axioms Storage.GC.kept_refs_stored
#print axioms Storage.GC.naive_gc_loses_chunk
#print axioms Storage.Thinning.thin_sublist
#print axioms Storage.Thinning.thin_keeps_newest
#print axioms Storage.Thinning.thin_keeps_window
#print axioms Storage.Thinning.thin_idem
#print axioms Storage.Thinning.thin_keeps_bucket
#print axioms Storage.Index.merge_comm
#print axioms Storage.Index.merge_assoc
#print axioms Storage.Index.merge_idem
#print axioms Storage.Index.converge
#print axioms Storage.Index.converge_versions
#print axioms Storage.Index.keep_both
#print axioms Storage.Index.concurrent_saves_both_shown
#print axioms Storage.Index.main_exists
#print axioms Storage.Index.main_unique
#print axioms Storage.Index.save_is_main
#print axioms Storage.Index.save_parentsOK
#print axioms Storage.BoxView.box_view_independent
#print axioms Storage.BoxView.worker_view_independent
#print axioms Storage.Integrity.tampered_rejected
#print axioms Storage.Integrity.read_sound
#print axioms Storage.Integrity.read_available
#print axioms Storage.Recovery.decode_encode
#print axioms Storage.Recovery.encode_decode
#print axioms Storage.Recovery.recover_all
#print axioms Storage.SpotCheck.pass_probability
#print axioms Storage.SpotCheck.pass_probability_le_exp
#print axioms Storage.PlacementRule.placeAll_perRegion_le
#print axioms Storage.PlacementRule.placeAll_survives_regions
#print axioms Storage.PlacementRule.placeAll_survives_all_levels
#print axioms Storage.PlacementRule.regions_first_shares_disk
#print axioms Storage.PlacementRule.regions_first_disk_loss
#print axioms Storage.PlacementRule.regions_first_region_loss
#print axioms Storage.RepairCleanup.step_preserves_live
#print axioms Storage.RepairCleanup.unchecked_cleanup_loses_piece
#print axioms Storage.RepairCleanup.unchecked_run_reachable
