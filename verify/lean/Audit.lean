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
