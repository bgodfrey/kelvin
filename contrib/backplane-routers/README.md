# Routers for Backplane's agents

An MCP server (`server.py`, one file) with two routers and length matching:

- `sketch_route`: Backplane's SketchRoute as ported to Kelvin. Takes seconds. Single nets and small groups.
- `krt_route`: [KiCadRoutingTools](https://github.com/drandyhaas/KiCadRoutingTools) (MIT, installed apart from this). Whole boards, differential
  pairs, impedance.
- `match_lengths`: Kelvin's `KelvinMatchLengths`. Equal lengths for nets that are routed already. Both routers do it too, after routing, with
  `length_groups`; the meanders are always Kelvin's.
- `route_job`: waits for a job, or cancels it.

A job never writes to the board it is asked about:

1. It copies the board and routes the copy.
2. It brings the result onto a second clean copy with Kelvin's `KelvinApplyRouting`, refills the zones and runs the design rule check there.
3. The answer has the new errors, what stayed open and what was not met. A clean result comes with the `kicad_edit` call that applies it to the
   open board as one undoable change. Without the agreement of the person there is no such call when there are new errors, more open connections than before, pairs or lengths that are
   not as asked for, or changed copper pours.

`KelvinApplyRouting` refuses when the pads, tracks, vias or zones of the open board have changed since the copy was made.

Planes: the routers keep tracks off inner layers that have a pour and next to no track, whatever the stackup calls them. On a board without
tracks that is every inner layer with a pour. `layers` names the layers to use instead, for inner layers that carry signals as well as a pour. The
answer says what was kept free (`kept_free`) and where the new tracks are (`new_tracks_by_layer`). `krt_route` does the same for single nets; its
pairs use F.Cu and B.Cu by default. A whole-board run chooses for itself and may use planes; the answer notes it, and routing by net names
instead keeps off them.

Memory and FPGA buses: the makers give the delay inside the package for each ball, and the tracks have to differ by it. `chip_ps` (or `chip_mm`)
takes those numbers. The tool then matches delay: a track on an outer layer counts less than one inside, and stacked microvias count with their
whole height, which KiCad's own length leaves out. Without them equal tracks are wrong for such a bus. A net with more than two pads counts all its branches together, so a
clock or address line that forks to two memory channels cannot be judged by its length here.

One job runs at a time, under a memory limit, and KiCadRoutingTools has no network. Jobs are kept for 7 days in `ROUTERS_STATE`.

## Setting up

    python3 -m venv venv && venv/bin/pip install pynng protobuf

Backplane: Settings > MCP servers > Paste:

    {"mcpServers": {"routers": {"command": "<venv>/bin/python", "args": ["<folder>/server.py"], "env": {
      "ROUTERS_KICAD_CLI": "<Kelvin runtime>/bin/kicad-cli",
      "ROUTERS_FORK_CLI": "<Backplane's KiCad>/bin/kicad-cli",
      "ROUTERS_KRT": "<KiCadRoutingTools>"}}}}

The Kelvin runtime needs the capabilities `kelvin-apply-routing` and `kelvin-match-lengths`, and Backplane has to run it too. `bwrap` and `systemd-run` are needed.
