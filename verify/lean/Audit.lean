import CoreProofs
-- the headline theorems may use only Lean's three standard axioms: no sorry, no std gaps
open StorageCore
#print axioms durable.rebuildable_spec
#print axioms durable.rebuildable_of_distinct
#print axioms gc.deletable_safe
#print axioms history.thin_keeps
#print axioms index.merge_comm
#print axioms index.merge_assoc
#print axioms index.merge_idem
#print axioms index.merge_union
#print axioms place.choose_never_reuses_disk
#print axioms repair.repairer_spec
#print axioms repair.apply_task_never_worse
#print axioms repair.apply_remove_never_worse
#print axioms ratio.effective_ratio_spec
#print axioms ratio.effective_ratio_below_k_differs
#print axioms ratio.apply_safe
#print axioms ratio.lose_new_spec
#print axioms ratio.next_step_spec
#print axioms ratio.start_spec
#print axioms migration_readable
#print axioms spot.pass_chance_spec
#print axioms spot.checks_needed_sound
#print axioms order.sort_u64_spec
#print axioms repair.alive_places_agree
#print axioms repair.plan_one_repairer
#print axioms throttle.take_budget
#print axioms throttle.take_eventually
#print axioms budget_window
#print axioms nearest.nearest_spec
#print axioms nearest.by_distance_spec
#print axioms gc.live_set_union
#print axioms gc.bundle_fate_delete_iff
#print axioms place.survivable_spec
