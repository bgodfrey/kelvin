use crate::core::{COMMANDS, ROUTE_STEPS};

use super::runs_outside;

macro_rules! applied {
    ($($rows:literal)?) => {
        concat!(
            "kelvin.apply: {revision,description,diff:{added,removed,modified:[{document,id,kind}]},warnings?:string[],touched?:[left,top,right,bottom] mm",
            $(",", $rows,)?
            "}"
        )
    };
}

macro_rules! planned {
    ($($rows:literal)?) => {
        concat!(
            "do.plan step result: {revision,applied,description,added:number,changed:number,removed:number,items:[{change,item,kind}],items_more?:number,unrouted?:{before,after},warnings?:string[],next?",
            $(",", $rows, " (absent in preview)",)?
            "}; over 6KB: {truncated,bytes,preview}"
        )
    };
}

macro_rules! git {
    ($value:literal) => {
        concat!("do.plan step result: ", $value, "; over 6KB: {truncated,bytes,preview}")
    };
}

macro_rules! git_read {
    ($value:literal) => {
        concat!("do.plan step result: ", $value, "; long lists: {showing,from,items}; over 6KB: {truncated,bytes,preview}")
    };
}

macro_rules! git_outcome {
    () => {
        git!("{result,success,message,fetched:[{branch,total,commits:[{hash,first_line,author,date_text}]}],head,clashes?:[{id,file,name,summary,ours,theirs,ours_at,theirs_at}],theirs_rev?,new_errors?:string[],reloaded?:true}")
    };
}

macro_rules! project {
    ($value:literal) => {
        concat!("do.plan step result: ", $value, "; over 6KB: {truncated,bytes,preview}")
    };
}

const ROUTE_STEP: &str = "full MCP tool result: {applied?:{revision,description,diff:{added,removed,modified:[{document,id,kind}]},output?},routing,corner_mode,nets:number[],layer,start:[x,y],end:[x,y],placing_via,note?}; points in nm";

pub(super) fn change_returns(name: &str) -> Option<&'static str> {
    operation_result(name).or_else(|| envelope(name))
}

fn envelope(name: &str) -> Option<&'static str> {
    if let Some(def) = COMMANDS.iter().find(|def| def.name == name) {
        return Some(if runs_outside(def.effects).is_some() { planned!() } else { applied!() });
    }
    ROUTE_STEPS.iter().any(|step| step.name == name).then_some(ROUTE_STEP)
}

fn operation_result(name: &str) -> Option<&'static str> {
    Some(match name {
        "design_block.place" | "item.add" | "bus_entry.add" | "rule_area.add" | "shape.add" | "text.add" | "text_box.add" | "table.add" | "symbol.place" | "wire.add" | "bus.add" | "junction.add" | "line.add" => {
            applied!("output?:[{document}]")
        }
        "design_block.place_as_sheet" | "graphics.import" | "image.add" | "sheet.add" | "sheet.add_from_file" | "sheet.import" | "sheet.save_copy" => applied!("output?:[{document}]"),
        "schematic.replace" => applied!("output:[{document}?,{replaced:boolean}]"),
        "clipboard.paste" => applied!("output?:[{document}?|{pasted:id[],skipped:number,cells?:number}]"),
        "circuit.paste" => applied!("output:[{document}?,{symbols:number,footprints:number,tracks:number,left_out:number,references:string[],connections:[{change,net,groups:string[][]}],connection_summary,update:{report:[{severity,kind,message,reference?}]}}]"),
        "project.create" => applied!("output:[{written:string[]}]"),
        "schematic.create" => applied!("output:[{document,file}]"),
        "board.link_symbols" => applied!("output:[{linked:number,renamed_nets:number}]"),

        "board.autoroute" => applied!(
            "output:[{routed,connections,vias,length_nm,elapsed_ms,failed:[{net,from_name,to_name,at,to,reason}],not_tried:[{net,from_name,to_name,reason}],not_tried_count,skipped,narrowed,warnings:[{code,count,items}],stopped,cancelled,run_id?,held?,continue_id?,continue_max_seconds?,board_opens?,net_opens?,board_copper?,retry?,repair?,pairs?,dfm?,intent?,preset} | {plan_only:true,connections,nets,layers,pairs,skipped,blocking,preset,...},{zones,refused:string[],warnings?}?]"
        ),
        "board.autoroute_accept" | "board.merge_autorouted" => applied!(
            "output:[{discarded:true,held:false} | {kept:string[],reroute_nets:string[],held:false,next?,board_opens,board_copper} | autoroute report with run_id,board_opens,board_copper,not_applied?,{zones,refused:string[],warnings?}?]"
        ),
        "zone.fill" => applied!("output:[{zones:number,refused:string[],refill_converged:boolean,warnings?:string[]}]"),
        "zone.fill_selected" | "zone.fill_dirty" => applied!("output:[{warnings:string[]}?,{filled:id[]}]"),
        "zone.merge" => applied!("output:[{merged:id,removed:id[]}]"),
        "zone.duplicate" => applied!("output:[{zone:id}]"),
        "zone.move_priority" => applied!("output:[{changed:boolean,needs_refill:id[]}]"),
        "zone.auto_assign_priorities" => applied!("output:[{changed:boolean}]"),

        "board.route" | "board.route_diff_pair" => applied!("output:[{length_mm,vias:number}]"),
        "board.route_ribbon" => applied!("output:[{tracks:number,length_mm,vias:number}]"),
        "board.autoroute_selected" => applied!("output:[{routed,failed}]"),
        "board.fanout" => applied!(
            "output:[{preview,applied,max_distance_mm,pads,covered_count,added_count,unresolved_count,covered:string[],added:[{pad,net,to,at:[x,y] mm}],unresolved:[{pad,net,why}],violations_before?,violations_after?,unconnected_before?,unconnected_after?,warnings?:string[]}]"
        ),
        "board.stitch_vias" => applied!(
            "output:[{net,diameter,drill,spacing,offset,places_tried,skipped_without_room,removed_by_drc,placed,drc_rounds,gave_up,violations_before,violations_after,connected?,isolated?:[x,y][] mm,opens,removed_for?,association?,blocked?:[{at,reason}],warnings?:string[],left?:[{what,why,fix}]}]"
        ),
        "board.place_footprint" => applied!("output:[{placed:reference,at_mm:[x,y],orientation,side,edge_checked,warning?,left?:[{what,why,at,fix}]}]"),
        "board.place_footprints" => applied!("output:[{placed:id[]}]"),
        "board.test_points" => applied!("output:[{suggestions:[{net,ref?,pad?,trace?,diameter_mm?,at_mm,side}],missing:string[]}]"),
        "board.stretch" => applied!("output:[{moved:number}]"),
        "board.place_pattern" => applied!("output:[{placed:[{ref,from_mm,to_mm}]}]"),
        "board.place_group" => applied!("output:[{placed:[{ref,from_mm:[x,y],to_mm:[x,y],orientation}],left?:[{what,why,at,fix}],warning?}]"),
        "board.decouple" => applied!("output:[{ic,placed:[{ref,pin,from_mm:[x,y],to_mm:[x,y],dist_mm,orientation}],left?:[{what,why,at,fix}]}]"),
        "board.open_channel" => applied!("output:[{moved:[{ref,from_mm:[x,y],to_mm:[x,y],shift_mm}],clear:boolean,left?:[{what,why,at,fix}]}]"),
        "board.arrange" => applied!("output:[{placed:number,wire_mm:[before,after],crossings:[before,after],no_room?:reference[]}]"),
        "board.autoplace_selected" | "board.autoplace_offboard" => applied!("output:[{placed:id[],cancelled?:true}]"),
        "board.exchange_footprints" => applied!("output:[{report:[{severity,message}],left?:[{what,why,fix}],warning?}]"),
        "board.update_from_schematic" => applied!("output:[{report:[{severity,message,kind?,reference?}]}]"),
        "board.import_netlist" => planned!("output:[{report:[{severity,message,kind?,reference?}]}]"),
        "reference.rename" | "board.rename_nets" => applied!("output:[{renamed:{[old]:new}}]"),
        "net.rename" => applied!(
            "output:[{from,to,changed:[{sheet,kind,at:[x,y] mm,id}],more?:number,warnings:[{text,reason,sheet?,kind?,at?,id?}],left:[{sheet,kind,at,id,what,why,fix}],joined?:{with,pads},next?}]"
        ),

        "board.find" => applied!("output:[{hits:[{kind,id,text,position?:[x,y]}]}]"),
        "board.find_footprint" => applied!("output:[{id,reference}]"),
        "board.footprint_associations" => applied!("output:[{details:{title,groups:[{name,rows:[{label,value,note}],missing}]}}]"),
        "board.patch_fields" => applied!("output:[{fields:[{footprint,field,shown}],total}]"),
        "board.tidy_silkscreen" => applied!("output:[{moves:[{reference,from:[x,y],to:[x,y],turn_degrees?:90,why}],stays:[{reference,why}]}]"),
        "board.reannotate" => applied!("output:[{report:[{severity,message}],applied:boolean}]"),
        "board.cleanup_graphics" | "footprint.cleanup_graphics" => applied!("output:[{report:[{severity,message,items:id[]}]}]"),
        "board_item.shape_traces" => applied!("output:[{traces:[{net,made:'polygon'|'tracks',added:id[],removed:id[],length,cut_percent:number[],limited:number}]}]"),
        "board.optimize_tracks" => applied!("output:[{considered,optimized,skipped:{diff_pair,arcs,locked},loops_removed,tracks_before,tracks_after,length_saved,removed:id[],added:id[]}]"),
        "board.cleanup_tracks_and_vias" => applied!("output:[{report:[{severity,message,items:id[]}],zones?:{zones,refused:string[],warnings?}}]"),
        "footprint.checker" => applied!("output:[{report:[{severity,message,at:[x,y],items,descriptions}]}]"),
        "footprint.wizard" => applied!("output:[{report:[{severity,message}],footprint:lib_id}]"),
        "footprint.repair_footprint" | "board.repair_board" => applied!("output:[{duplicates:number}]"),
        "board.repeat_layout" => applied!("output:[{copied:number,targets:[{id,name,copied:boolean,reason?}]}]"),
        "board.repeat_sheet" => applied!("output:[{placed,skipped:string[]}]"),
        "board.generate_rule_areas" => applied!("output:[{generated:string[]}]"),
        "board.regenerate_generators" => applied!("output:[{generators:[{id,status:'too_long'|'too_short'|'tuned',tuning_length,delay_ps?}]}]"),
        "board.place_tuning_pattern" | "board.move_tuning_pattern" | "board.edit_tuning_pattern" | "board_item.move_point" => applied!("output?:[{id,status:'too_long'|'too_short'|'tuned',tuning_length,delay_ps?}]"),
        "board.inject_marker" => applied!("output:[{id}]"),
        "board.collect_3d_models" => applied!("output:[{embedded:number,message}]"),
        "board.auto_migrate_3d_models" => applied!("output:[{rewritten:number,changes:{reference:string,old:string,new:string}[]}]"),
        "board.migrate_3d_models" => planned!("output:[{replaced:number,names:number,changes:{reference:string,old:string,new:string}[]}]"),
        "board.import_specctra_session" => applied!("output:[{skipped:number}]"),
        "board.swap_pad_nets" | "board.swap_gate_nets" => applied!("output:[{changed:boolean}]"),
        "zone_hatch_offsets.set" => applied!("output?:[{layers:string[],warning:string}]"),
        "board.set_enabled_layers" => applied!("output:[{removed_layers:string[]}]"),
        "board_stackup.apply_preset" => applied!("output:[{preset,name,copper_layers,board_thickness,source}]"),
        "board_stackup.impedance_targets" => applied!(
            "output:[{planes:string[],planes_without_zone:string[],pours_on_signal_layers:string[],targets:[{netclass,profile,layers:[{signal_layer,top_reference_layer,bottom_reference_layer,width,diff_pair_gap,delay}],skipped:[{layer,reason}],kept_own_width_mm}]}]"
        ),
        "board.apply_rule_preset" => applied!("output:[{preset,changes:object[],kelvin_only:{first_bend:number,interlayer:number|null}}]"),
        "board.set_net_rule" => applied!("output:[{net,rule,changed,nets_changed:number|null,wins:boolean,still:[{rule,value,layers:string[]}],note:string|null}]"),
        "board.set_signal_type" => applied!("output:[{signal,netclass,profile,layers:[{signal_layer,width,diff_pair_gap}],skipped:[{layer,reason}],warnings:string[]}]"),
        "fab.apply_house" => applied!("output:[[{setting,now,house,action}]]"),
        "project.copy_setup" => planned!("output:[[{part,result}]]"),
        "design_block.apply_layout" => applied!("output:[{applied,groups,skipped,failures:[{group,reason}],netless_copper,message}]"),
        "footprint.save_to_board" => applied!("output:[{footprint:id}]"),
        "board.export_footprints" => applied!("output:[{library,footprints:string[]}]"),
        "component.place" => applied!("output:[{id,component,library,tables:string[],absolute_uri:boolean}]"),
        "component.update" => applied!("output:[{changed:string[]}]"),
        "part.import" => planned!(
            "output:[{number,mpn,manufacturer,package,description,datasheet,supply:{category,stock,basic,price,url}|null,data_is_old,symbol_id,footprint_id,already_present,units,model,verification:{pins,pads,pins_without_pad,pads_without_pin,symbol_messages,footprint_messages}}]"
        ),

        "schematic.annotate" | "annotation.clear" => applied!("output:[{messages:[{severity,message}],changed:number}]"),
        "annotation.increment" => applied!("output:[{changed:number}]"),
        "schematic.update_from_board" => applied!("output:[{changes:number,messages:[{severity,message}]}]"),
        "bus_migration.apply" => applied!("output:[{messages:[{severity,message}],details:{title,groups:[{name,rows:[{value}]}]}}]"),
        "project.remap_symbols" => applied!("output:[{remapped:number,messages:[{severity,message}]}]"),
        "project.rescue_symbols" => applied!("output:[{rescued:number,messages:[{severity,message}]}]"),
        "symbol.update" => applied!("output:[{messages:[{severity,message}],changed:number}]"),
        "symbol.update_from_editor" => applied!("output:[{changed:string[]}]"),
        "symbol.set_footprint_defaults" => applied!("output:[{defaults,count:number}]"),
        "schematic.tidy" => applied!("output:[{arranged:number,wires:number,labels:number,power_symbols:number,paper,left:string[],sections?:string[],look?:string[],at?:object,no_sections?}]"),
        "board_layers.set_track_direction" => applied!("output:[{layer,direction}]"),
        "board_layers.set_route_costs" => applied!("output:[{via_mm,across_percent}]"),
        "symbol.add_power_flag" => applied!("output:[{net,flag_id,angle,document}]"),
        "symbol_library.apply_fields_table" => applied!("output:[{created:string[],changed:string[]}]"),
        "board.save_timing_group" => applied!("output:[{group,receivers,confirm,notes}]; receivers as in board.timing"),
        "board.remove_timing_group" => applied!("output:[{removed:string}]"),
        "board.retune_receiver" => applied!("output:[{receiver,driver,before_ps,after_ps,target_ps,how,pattern:id,receivers:[{driver,receiver,before_ps,after_ps}]}]"),
        "pin.swap_pairs" | "pin.swap_gates" => applied!("output:[{reference,kind,before:[string,string],after:[string,string],basis,pins:[{net,from,to,function,pin_at_to}],firmware:string,saves_mm,crossings_removed}]"),
        "pin.connect" => applied!("output:[{connected:[{pin,net,by}],removed:number}]"),
        "pin.helper" => applied!("output:[{added:id[]}]"),

        "project.new" | "project.from_template" => project!("{project:path}"),
        "project.templates" => project!("{folders:{user,system,default},templates:[{base_path,title,description,icon,category:'user'|'system'|'browsed',error}]}"),
        "project.tree" => project!("{root,project_file,exists,items:[{name,path,kind,root_file}]} | with dir: {items}"),
        "project.recent" => project!("[{project,exists}]"),
        "project.remember" | "project.forget" => project!("string[] (project history)"),
        "project.archive" => project!("{archive:path,report:[{severity,message}]}"),
        "project.unarchive" => project!("{report:[{severity,message}]}"),
        "project.backup" => project!("{outcome:'disabled'|'incremental_format'|'too_soon'|'unchanged'} | {outcome:'written',file,removed:path[],unread?:string[]}"),
        "project.lock" => project!("{lock_file,exists,owner|null}"),
        "project.import" => project!(
            "{project,schematics:path[]|null,board:path|null,symbol_library,footprint_library,footprint_cache,source_footprint_libraries,footprint_assignments_relinked,footprint_assignments_kept_on_source,footprints_saved_to_cache,footprints_linked_to_cache,footprints_linked_to_source,footprints_unresolved,reports:[{severity,message}],log:string[],log_text}"
        ),
        "project.import_schematic" => project!("{project,schematics:path[],symbol_library,log:string[],log_text,reloaded?:true}"),
        "project.import_board" => project!("{project,board,format,log:string[],log_text,reloaded?:true}"),
        "project.import_board_layers" => project!("{format,layers:[{name,auto,permitted:string[],required}]}"),
        "pcm.repositories" => project!("[{id,name,url}]"),
        "pcm.packages" => project!("{repository,packages:[{identifier,name,description,type,author,license,tags,versions:[{version,status,kicad_version,compatible}],state}],report:[{severity,message}]}"),
        "pcm.installed" => project!("[{package:{identifier,name,description,type,author,license,tags,versions},version,repository,pinned,installed_at}]"),
        "pcm.install" | "pcm.install_file" => project!("{package,version,update:boolean,report:[{severity,message}]}"),
        "pcm.uninstall" => project!("{report:[{severity,message}]}"),
        "pcm.pin" => project!("{package,pinned:boolean}"),

        "vcs.repository" => git_read!(
            "{repository:false,directory} | {repository:true,workdir,project_prefix,branch,upstream,remote,remote_url,connection,remote_user,has_password,ssh_key,ssh_key_has_password,default_ssh_key,has_remote,has_changes,has_local_commits,head,author:{name,email},projects}"
        ),
        "vcs.status" => git_read!("{branch,upstream,files:[{path,status,flags}]}"),
        "vcs.changes" => git_read!("{files:[{path,status,flags}]}"),
        "vcs.log" => git_read!("{commits:[{hash,first_line,message,author,date,date_text}]}"),
        "vcs.diff" => git_read!("{files:[{path,change}],patch}"),
        "vcs.branches" => git_read!("{current,branches:string[],all:[{name,message,date,date_text,remote}]}"),
        "vcs.history" => git_read!("{snapshots:[{hash,date,date_text,iso_text,summary,files_changed,changed_files}]}"),
        "vcs.pcb_merge" => git_read!("{we_modified_they_deleted:id[],they_modified_we_deleted:id[],both_modified:id[]}"),
        "vcs.compare" => git_read!("{title,summary,counts,total,shown,changes:[{status,category,name,change,details?,area_mm?,sheet?,motion?:{dx_mm,dy_mm,rotation_deg,flipped}}],more?:string}"),
        "vcs.review" => git_read!("{path,pins:[{id,file,x_mm,y_mm,author,note,created,resolved}],open:number,total:number}"),
        "vcs.init" => git!("{result,success,errors?:string[]}"),
        "vcs.remove" => git!("{deleted:boolean}"),
        "vcs.add" | "vcs.remove_from_index" => git!("{done,skipped,failed}"),
        "vcs.commit" | "vcs.amend" => git!("{head,branch}"),
        "vcs.branch" => git!("{branch}"),
        "vcs.switch" => git!("{branch,head,reloaded:true}"),
        "vcs.revert" => git!("{reloaded:true}"),
        "vcs.remote" => git!("{origin:url}"),
        "vcs.fetch" => git!("{remote}"),
        "vcs.pull" | "vcs.rebase" => git_outcome!(),
        "vcs.push" => git!("{result,success,message,upstream,replaceable}"),
        "vcs.reset_to_upstream" => git!("{head,reloaded:true}"),
        "vcs.history_snapshot" => git!("{committed,head}"),
        "vcs.history_restore" => git!("{head,reloaded:true}"),
        "vcs.history_tag_save" => git!("{tagged}"),
        "vcs.clone" => git!("{path,name,projects}"),
        "vcs.pin_add" => git!("{id:number,path}"),
        "vcs.pin_resolve" => git!("{id:number,resolved:boolean}"),
        "vcs.pin_remove" => git!("{removed:number}"),
        _ => return None,
    })
}
