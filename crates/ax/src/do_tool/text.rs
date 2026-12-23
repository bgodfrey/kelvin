pub(super) const START_LOCAL: &str = "Kelvin places, routes, checks and delivers KiCad boards: call do {path:\".\",code}. Never script pcbnew or type tracks (that skips DRC and ERC): kelvin.apply(\"board.autoplace_offboard\",{}) and (\"board.autoroute\",{retry:true}) do the layout. New project: path:\"name.kicad_pro\",create:true. Settings: do {path,setup,save:true}. Fab files: save:true, deliver:{folder:\"fab\"}.";
pub(super) const START_ATTACHED: &str = "Kelvin places, routes and checks the open design: call do {code}. Never script pcbnew or type tracks (that skips DRC and ERC): kelvin.apply(\"board.autoplace_offboard\",{}) and (\"board.autoroute\",{retry:true}) do the layout. Add save:true for edits.";
pub(super) const BODY: &str = r#"Batch JS reads and edits. Return objects. Throws roll back design edits. Only persisted:true means saved. Fix refusals in place. Never discard to retry. Add look:"R1" to see a read or edit.
Parts: return kelvin.find({ref:"R*"}). Edit many in one undo: kelvin.patch([{ref:"R1",value:"4k7"},{ref:"R2",pos:[10,5]}]). Board commands use nm, find and measure use mm.
Lay out: new board, return kelvin.build({parts,nets,board:{place:"auto",size_mm:[w,h]},finish:true}). Existing board: do {dsl:"decouple U1 caps=C1,C2; route all max=60; pour GND layers=F.Cu,B.Cu thermal=auto; stitch GND; converge; check"}; open {format:"dsl"} lists the board; pairs use board.route_diff_pair. Stop when the checks pass.
New part: return kelvin.lib.create({library:"Local",register:true,brief:true,name,pins:[{number,type,at_mm,size_mm}]}). SPICE: search "simulate"."#;

#[cfg(test)]
mod tests {
    use crate::do_tool::instructions;

    #[test]
    fn the_instructions_fit_what_claude_code_passes_on() {
        for attached in [false, true] {
            let length = instructions(attached).chars().count();
            assert!(length <= 2_500, "the instructions are at most 2,500 characters: {length}");
        }
    }
}
