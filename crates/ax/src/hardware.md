HARDWARE. Build the best board an expert could make for this brief, not the first one that passes. The brief, the datasheet and the board house win over the numbers here.

Work
1. Decide the circuit. For each chip start from its maker's typical application and layout example, then make it right for this brief. Where a pin, a limit or a layout rule is not certain, open the datasheet (address in kelvin.lib.symbol(id).datasheet); never guess one. Look up pins in one call: return ["LM358","AMS1117-3.3"].map(q=>{const id=kelvin.lib.find(q,{kind:"symbol"}).hits[0].id,s=kelvin.lib.symbol(id);return [id,s.footprint,s.pins.map(p=>p.n+":"+p.name).join(" ")]})
2. Draft. kelvin.setup rules and kelvin.build go in one do with save: true and limit: 600. Auto layout draws the schematic, places and routes in seconds. It is a draft.
3. Inspect. Look at the schematic and the 3D top view, and closer at a crowded or critical part with look: "sch:U1" or "pcb:U1". Would the maker of the chip print this page and this layout in its datasheet? Read as the reviewer who has to sign: follow each supply, each signal and each return from pin to pin, and compare with the sections below. Write down every fault before you touch one.
4. Correct all of them in one call, naming only what moves; the rest stays.
   Schematic: kelvin.tidy_schematic({sections:{"Left gain":{at:{C4:[30,12],R2:[18,20,270]}}}}), in the coordinates of schematic_at. A scattered chain gets all its seats and wires at once.
   Board: kelvin.patch({C3:{pos:[112.4,108.2],angle:90},L1:{pos:[118,106]}}), in those of board.at. Tracks of moved parts are routed again.
   A wrong size, anchor or side, or a crowded board: change board.size_mm, anchors_mm or preferred_mm and build again on the empty board.
5. Look again. Stop when you find nothing you would send back, usually after one or two rounds. One board needs no helper bots.
- Rules: kelvin.setup({net_classes:{classes:[{name:"Power",track_mm:1,clearance_mm:0.2,via_mm:0.6,via_drill_mm:0.3}],patterns:[{pattern:"+12V",netclass:"Power"}]}}). Give every node that carries the current its class, also between connector, fuse, diode and switch. Chips with pins 0.5 mm apart or closer need small vias in every class, set before the first build: via_mm:0.45, via_drill_mm:0.2, clearance_mm:0.127 and constraints:{min_clearance_mm:0.127,min_track_mm:0.127,min_via_diameter_mm:0.45,min_through_hole_diameter_mm:0.2} beside net_classes.
- Beside the NEW BOARD example kelvin.build takes sections, notes:["short fact"], board.preferred_mm (a rough place it may adjust) and board.keepouts:[{name:"ANT",box_mm:[x1,y1,x2,y2],layers:["F.Cu","B.Cu"],forbids:["tracks","vias","copperpour"]}].

Circuit: right at the worst corner, survives its user
- Calculate at the extremes of input, load, tolerance and temperature. Put the results that set a value in notes: divider, gain, corner frequency, ripple, limit current, junction temperature.
- A brief lists the minimum. Every connector that leaves the board gets protection: ESD array on USB data, TVS on CAN or RS-485, fuse, reverse-polarity part and TVS on a DC input. A TVS stands off the highest normal input and clamps under the rating of what follows. Ceramic input capacitors alone ring to twice the input on hot plug: add an electrolytic beside them.
- Write ratings in the value (10u 35V X7R): 1.5 x the rail at least, 2 x for ceramics from 1 uF, which lose about half their value near the rating. Inductor saturation above the peak current, power parts at half their rating.
- Linear regulator: (Vin - Vout) x I over 0.4 W in SOT-23-5 or 1 W in SOT-223 calls for a buck. Check dropout at the lowest input and the output capacitor the datasheet asks for.
- No node is undefined at power-up: gate pulldowns, enable, reset, boot and strap levels. Loads that are coils get a flyback path. Spare op-amps are followers on a mid level, spare logic inputs are tied.
- Every supply pin has its own capacitor, smallest value nearest, every supply its bulk. Crystal capacitors are 2 x (load - 4 pF).
- Choose GPIO by package side, so each bus leaves toward its part without crossing.
- Make it testable: programming header, a test point or header pin on each rail and key signal, ground beside them, a power LED.
- Symbol, footprint and part number are one part: pin 1 of a SOT-23 differs between makers, and so do inductor and connector pads. Put the exact number of each chip, connector and power part you are sure of in one kelvin.patch({U1:{fields:{MPN:"AP2112K-3.3TRG1"}}}).
- A filter, gain or loop you cannot settle by hand: kelvin.sim.run({netlist,command,measure}).
- Choose common parts with stock and several makers. Name in your answer what you added, or left out and why.

Schematic: a stranger understands it in a minute
- sections:{"3.3 V supply":["U2","C1"]}, one for each path a reader follows: a whole supply from connector to output, a whole channel, a chip with everything on its pins. Sections also group the parts on the board.
- Signal runs left to right in one straight line, rails on top, ground at the bottom. Each part stands at the pin it serves: feedback level beside its amplifier, divider at the pin that reads it, capacitors of one rail in a row at the chip.
- Wires inside a section. A net that leaves it gets a boxed label by itself. Connectors face inward from the edge, and their value says what plugs in. A line that passes through a part, as USB through its ESD array, enters on the left pin and leaves on the right pin of the same net, never around the part. Copies of a circuit share one section, one under the other at the same offsets, up to four in a column.
- The title block says what the board is and its rating: kelvin.setup({title_block:{title:"Motor driver, 12 V 3 A"}}).
- Seats are symbol origins in 1.27 mm, y down, rotation counter-clockwise. R and C stand up, pin 1 at [0,-3], pin 2 at [0,3]; at 90 pin 1 is left. LED and diode lie flat, K at [-3,0], A at [3,0]. Another pin is at [x_mm/1.27,-y_mm/1.27] of kelvin.lib.symbol. Line up pins that join. Names need room: standing parts 10 apart, lying parts one above the other 7 apart, and between two pins a straight wire longer than the net name, so the name lies on it and needs no stub.
- Auto layout is good at chips with many pins, connectors and capacitor rows. It scatters a chain: draw a supply, an amplifier channel, a filter or a driver yourself, in the build, from input to output on one line. A repeated one is one function called for each copy. Non-inverting stage:
  {at:{C7:[18,3,90],R4:[24,6],U1A:[34,5],R5:[34,13,270],R6:[28,20]},wires:[["C7.2","R4.1","U1.3"],["U1.2",[28,13],"R5.2"],[[28,13],"R6.1"],["U1.1",[40,13],"R5.1"]]}

Placement: this decides whether the board works
- Rank the connections by the length they tolerate. First connectors, buttons, displays and antennas, each at the edge nearest the part it serves, mouth outward with room for the plug and the hand, as anchors_mm. Turn each chip so its pins face what they join. Then switching loops, antenna feeds, decoupling, crystals and feedback; then the rest. When two parts want one spot, the one that tolerates length moves.
- Leave a lane for every signal that has to pass between parts, room for a via at each ground pad, and 2 mm free before a fine-pitch row. A small part stands in line with its pin, not across its neighbours. Power enters, is protected, converted and used in a line along one side; sensitive analog and logic are on the other.
- Protection comes first after the connector: its track passes through the pad of the TVS or ESD part before anything else, with ground vias at that part.
- Switching regulator, in this order: input ceramic tight across supply and ground pins, catch diode the same, inductor at the switch pin with small copper, output capacitor returning to the same ground, divider at the feedback pin with its sense track from the output capacitor, away from the inductor.
- Amplifier: feedback and gain resistors touch the inverting pin, that node is the shortest on the board, input and output leave on opposite sides. Reference and filter capacitors at the pin that reads them.
- A bulk capacitor turns its supply pad to the pin it feeds and its ground pad to the ground of that loop, within 10 mm.
- Decoupling within 2 mm of its pin, same side, ground via at its pad. Crystal within 5 mm, its two tracks equal, nothing routed under it.
- Repeated channels: same offsets from each chip, moved or mirrored, so they behave alike.
- Heat: spread hot parts, give them copper and vias, keep electrolytics and sensors away. A temperature sensor stands far from regulators and radios.
- Antenna feed: matching parts in one straight line in circuit order, each part to ground with its pad on that line and its own via, 50 ohm track over whole ground.
- An antenna overhangs or touches the edge, with no copper, parts or tracks under it on any layer.
- Courtyards fill a third to a half of the board. A brief's maximum is a limit, not a target. Polarized parts face one way, parts stand in rows, 0603 or larger for hand assembly, 3 mm from an edge that is snapped.
- USB-C: Connector_USB:USB_C_Receptacle_GCT_USB4105-xx-A_16P_TopMnt_Horizontal has a 3D body, the HRO one has none.

Copper: every current has a short way back
- 1 oz outer copper, 10 C rise: 0.5 mm carries 1 A, 1 mm 2 A, 2.5 mm 4 A; a 0.3 mm via carries 1 A. A supply rail is at least 0.3 mm and narrows only at a fine-pitch pad.
- Two layers: parts and signals in front, the back one unbroken ground. Pour GND on F.Cu and B.Cu. Back tracks are short hops, never a slot across the return of a fast or quiet signal. Do not split analog and digital ground: separate them by placement. From four layers on, layer 2 is whole ground.
- USB and other pairs: both lines on one layer, side by side, over unbroken ground, under 25 mm to the chip. A signal that changes layers has a ground via beside it. Pass pairs:true to board.autoroute. Check skew, width, gap and reference planes after the last repair. Zero opens alone cannot confirm impedance.
- A crossing that equal pins, channels or gates can undo: swap them in the circuit, not with vias. Leave no copper island without a ground via.
- kelvin.build adds vias under exposed pads and a pour on a regulator's output tab. Check finish.heat_vias and finish.heat_pours, and finish.capacitor_vias. An autoroute adds none of these: to route again after moving parts, delete the tracks and vias, then run the same build again.

Finish: ready to order and to use
- board.title is the name and revision. board.labels names every connector and each of its pins, with voltage and polarity, and LEDs and buttons by what they do. Text is 1 mm, readable with the parts mounted, reference texts stay shown.
- finish.measured: far_capacitors empty, thin_rails empty, back_mm under a fifth of track_mm. No open net and no error. If nets stay open, run kelvin.converge({budget_s: 300}) with limit: 600: it nudges parts, or takes up the tracks and routes the whole board again, and keeps only gains. Route everything in one call: nets routed in parts wall in the ones that come later. Read blocked.failed for blockers and suggested moves. Check fixed connectors and board dimensions before changing placement. Do not write a router.
- Voltage drop: kelvin.xray({power: {J1: 12}}), on every rail over 1 A.
