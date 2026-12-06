# Every release test runs the alerts service: even the first box must honor a
# fleet-wide pause. This named test adds the ordered rollout scenarios.
args: import ./releases.nix args
