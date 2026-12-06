import UpdatesProofs

-- core/updates/core: extracted policy and its imported model bridge
#print axioms UpdatesCore.plan_spec
#print axioms UpdatesCore.authorize_spec
#print axioms UpdatesCore.rollback_allowed_spec
#print axioms UpdatesCore.next_counter_spec
#print axioms UpdatesCore.older_authorization_refused
#print axioms UpdatesCore.withdrawal_refused
#print axioms UpdatesCore.authorization_never_decreases
#print axioms UpdatesCore.mismatched_signers_refused
#print axioms UpdatesCore.incompatible_target_refused
#print axioms UpdatesCore.exhausted_counter_refused
#print axioms Fleet.Policy.authorize_monotonic
#print axioms Fleet.Policy.rollback_authorize_matches
