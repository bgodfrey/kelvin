# Routers for Backplane's agents

An MCP server (`server.py`, one file) with two routers:

- `sketch_route`: Backplane's SketchRoute as ported to Kelvin. Takes seconds. Single nets and small groups.
- `krt_route`: [KiCadRoutingTools](https://github.com/drandyhaas/KiCadRoutingTools) (MIT, installed apart from this). Whole boards, differential
  pairs, matched lengths, impedance.
- `route_job`: waits for a job, or cancels it.

A job never writes to the board it is asked about:

1. It copies the board and routes the copy.
2. It brings the result onto a second clean copy with Kelvin's `KelvinApplyRouting`, refills the zones and runs the design rule check there.
3. The answer has the new errors, what stayed open and what was not met. A clean result comes with the `kicad_edit` call that applies it to the
   open board as one undoable change. Without the agreement of the person there is no such call when there are new errors, pairs or lengths that are
   not as asked for, or changed copper pours.

`KelvinApplyRouting` refuses when the pads, tracks, vias or zones of the open board have changed since the copy was made.

One job runs at a time, under a memory limit, and KiCadRoutingTools has no network. Jobs are kept for 7 days in `ROUTERS_STATE`.

## Setting up

    python3 -m venv venv && venv/bin/pip install pynng protobuf

Backplane: Settings > MCP servers > Paste:

    {"mcpServers": {"routers": {"command": "<venv>/bin/python", "args": ["<folder>/server.py"], "env": {
      "ROUTERS_KICAD_CLI": "<Kelvin runtime>/bin/kicad-cli",
      "ROUTERS_FORK_CLI": "<Backplane's KiCad>/bin/kicad-cli",
      "ROUTERS_KRT": "<KiCadRoutingTools>"}}}}

The Kelvin runtime needs the capability `kelvin-apply-routing`, and Backplane has to run it too. `bwrap` and `systemd-run` are needed.
