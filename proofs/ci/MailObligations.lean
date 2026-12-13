import MailProofs.Rules
open Aeneas Aeneas.Std Result
namespace RepositoryMailObligations
open MailCore
example (boxes required : U64) (deviceTook : Bool) :
    hold.may_drop boxes required deviceTook ⦃ r => r = deviceTook ⦄ :=
  hold.may_drop_spec boxes required deviceTook
example (boxes required : U64) :
    hold.may_drop boxes required false ⦃ r => r = false ⦄ :=
  hold.box_counts_never_release boxes required
end RepositoryMailObligations
set_option format.width 100000
#print axioms MailCore.hold.may_drop_spec
#print axioms MailCore.hold.box_counts_never_release
