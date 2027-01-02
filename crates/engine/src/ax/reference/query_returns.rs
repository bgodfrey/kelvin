pub(super) fn query_returns(name: &str) -> Option<&'static str> {
    Some(match name {
        "summary" => r#"{project:string|null,directory:string,revision:number,undo:number,redo:number,documents:{document:string,kind:"board"|"drawing_sheet"|"footprint"|"schematic",items:number,counts:Record<string,number>,modified:boolean}[],sheets:{path:string,page:string,document:string}[],load_errors:string[],not_shown:string[]}"#,
        "items" => r#"{document:string,total:number,offset:number,items:{id:string,kind:string,x?:number,y?:number,label?:string}[],next_offset?:number}"#,
        "item" => r#"{document:string,id:string,kind:string,label:string,text:string,x?:number,y?:number}"#,
        "item.properties" => r#"{document:string,id:string,kind:string,holder:string,properties:{name:string,group:string,type:"integer"|"number"|"boolean"|"string"|"enum"|"color"|"angle"|"integer or null"|"number or null",writable:boolean,unit?:string,choices?:{value:number,name:string}[]|string[],value?:number|boolean|string|{value:number,name?:string}|{r:number,g:number,b:number,a:number}|null,error?:string,incomplete?:string}[]}"#,
        "history" => r#"{revision:number,applied:number,entries:{label:string,author:{kind:"human"}|{kind:"agent",name:string},state:"applied"|"undone"}[]}"#,
        "components" => r#"{footprints:{id:string,reference:string,value:string,footprint:string,layer:string,x:number,y:number,path:string}[],symbols:{id:string,document:string,sheet:string,page:string,reference:string,value:string,lib_id:string,x:number,y:number,path:string}[]}"#,
        "nets" => r#"{nets:{code:number,name:string,class:string,pads:number}[]}"#,
        "layers" => r#"{layers:[]}|{layers:{id:number,name:string,user_name:string,copper:boolean,power:boolean,visible:boolean}[],copper_layers:number,active:number,opacity:{tracks:number,vias:number,pads:number,zones:number,images:number,shapes:number},high_contrast_mode:number,visible_items:string[]}"#,
        "variants" => r#"{schematic?:{names:string[],descriptions:Record<string,string>,current:string},board?:{names:string[],descriptions:Record<string,string>,current:string}}"#,
        "variant.compare" => r#"{from:string,to:string,versions:string[],parts:{reference:string,ids:string[],changes:{what:string,from:string,to:string,said:string,only_in?:"schematic"|"board"}[]}[]}"#,
        "variant.item" => r#"{id:string,variant:string,sheet_path:string|null,attributes:{dnp?:boolean,exclude_from_bom?:boolean,exclude_from_sim?:boolean,exclude_from_board?:boolean,exclude_from_pos_files?:boolean},fields:{name:string,text:string|null}[]}"#,

        "annotation.check" => r#"{kind:"unannotated"|"extra_units"|"duplicate_reference"|"different_unit_value",message:string,items:{symbol:string,document:string,sheet_path:string}[]}[]"#,
        "grid.snap" => r#"{at:[number,number],grid:number,snapped_to:"grid"|"anchor"|"none",item:string|null,document?:string}"#,
        "terminal.point" => r#"{terminal:boolean,document?:string}"#,
        "schematic.wire_label_name" => r#"{name:string,document?:string}"#,
        "bus.members" => r#"{members:Member[]}; Member={name:string,ui:string,members:Member[],submenu:boolean}"#,
        "symbol.fields" => r#"{rows:{reference:string,unit:number,id:string,sheet:string,fields:Record<string,string>,dnp:boolean,exclude_from_board:boolean,exclude_from_bom:boolean,exclude_from_pos_files:boolean,exclude_from_sim:boolean}[]}"#,
        "symbol.fields_table" => r#"{reference_column:string,preset:{name:string,sort_field:string,sort_asc:boolean,filter_string:string,group_symbols:boolean,exclude_dnp:boolean,include_excluded_from_bom:boolean,fields_ordered?:{name:string,label:string,show:boolean,group_by:boolean}[]},columns:{name:string,label:string,show:boolean,group_by:boolean}[],rows:{cells:string[],inherited:boolean[],symbols:{id:string,reference:string,unit:number,sheet:string}[],resolved?:string[],overridden?:boolean[],populated?:number,dnp?:number,excluded?:number,defaults?:string[],children?:{cells:string[],inherited:boolean[],resolved:string[],overridden:boolean[],populated:number,dnp:number,excluded:number,defaults:string[],symbols:{id:string,reference:string,unit:number,sheet:string}[]}[]}[],export?:string}"#,
        "schematic.find" => r#"{matches:{document:string,sheet:string,item:string,kind:string,name:string|null,text:string}[]}"#,
        "schematic.search" => r#"{columns:string[],rows:{id:string,sheet:string,cells:string[]}[]}"#,
        "board.footprint_pins" => r#"{ref:string,value:string,footprint:string,fields:Record<string,string>,dnp:boolean,in_bom:boolean,board_only:boolean,x:number,y:number,pads:{number:string,net:string,copper:boolean,through:boolean,name:string,type:string}[]}[]"#,
        "board.search" => r#"{columns:string[],rows:{id:string,cells:string[],members?:string[],keys?:number[]}[]}; id is a net code on tab nets|ratsnest; members,keys only on tab drills"#,

        "drc.markers" => r#"{pages:{title:string,markers:{key:string,severity:"error"|"warning"|"exclusion",text:string,items:{id:string,text:string}[],comment?:string}[]}[],errors:number,errors_overflowed:boolean,warnings:number,warnings_overflowed:boolean,exclusions:number,ignored:{title:string,tests:{code:string,text:string}[]},zone_fill?:{refilled:true,complete:boolean,zones:number,filled:number,empty:string[],refused:string[],refill_converged:boolean,footprint_zones_as_filled:number,warnings?:string[]}}; pages=[violations,unconnected,parity]; zone_fill only with refill"#,
        "erc.markers" => r#"{pages:{title:string,markers:{key:string,severity:"error"|"warning"|"exclusion",text:string,items:{id:string,text:string}[],comment?:string}[]}[],errors:number,warnings:number,exclusions:number,ignored:{title:string,tests:{code:string,text:string}[]}}"#,
        "drc.report" | "erc.report" => r#"{format:string,text:string}"#,
        "drc_rules" => r#"{file:string|null,exists:boolean,modified:boolean,text:string}"#,
        "drc_rules.matches" => r#"{rule:string,count:number,items:{id:string,description:string}[]}"#,
        "custom_rules.check" => r#"{messages:{severity:"error"|"warning"|"info",message:string,line?:number,offset?:number}[]}"#,
        "board.diff_footprint" | "board.inspect_clearance" | "board.inspect_constraints" | "board.inspect_violation" => r#"{pages:{title:string,lines:string[],layers?:{name:string,lines:string[]}[]}[]}"#,
        "sch.diff_symbol" => r#"{pages:{title:"Summary",lines:string[]}[]}"#,
        "design.audit" => r#"{check:"rail_mismatch",net:string,rows:{ref:string,pin:string,schematic_net:string,board_net:string}[]}|{check:"missing_3d",rows:{ref:string,reason:string}[]}"#,

        "board.autoroute_failed" => r#"{run_id:string,failed:{net:string,from?:string,to?:string,why?:string,blocker?:string,kind?:unknown,blocker_reason?:unknown,fix?:unknown,fix_reason?:unknown,gap_um?:unknown,need_um?:unknown,at_mm?:unknown,layer?:unknown}[],next_cursor:string|null,historical?:true}; long rows lose or shorten optional keys"#,
        "board.autoroute_intent" => r#"{intent_rev:string,board_only:boolean,layers:string[],plane_layers:string[],total_nets:number,role_counts:Record<"ground"|"power"|"diff_pair"|"clock"|"high_speed_bus"|"reset_strap"|"signal"|"analog_sensitive"|"switch_node"|"high_voltage"|"rf_protected"|"Decoupling",number>,blocking:{net:string,reason:string}[],warnings:string[],nets:{net:string,role:string,confidence:number,evidence:{source:string,detail:string,weight:number}[],hard:boolean,tier:number,protect:boolean,skip:boolean,pair_mate:string|null,max_skew_mm:number|null,forbid_plane_split:boolean,current_a:number|null,min_vias_per_jump:number|null,preferred_width_mm:Record<string,number>,clearance_mm:number|null,voltage:number|null,width_mm:number|null,min_width_mm:number|null,layers:string[]|null}[],decoupling:{ic_pad:string,cap_pad:string,rail:string,ground:string,distance_mm:number}[],next_cursor:string|null}"#,
        "select.similar" => r#"{kind,conditions:[{name,value,used}],ids:string[],other_sheets:string[]}"#,
        "board.expand_connection" | "board.filter_selection" | "board.select_net" | "board.select_sheet" | "board.sync_selection" | "board.unroute_segment_remainder" => r#"{ids:string[]}"#,
        "board.select_box" => r#"{ids:string[],untested:string[]}"#,
        "board.select_lasso" => r#"{ids:string[],mode:"inside"|"touching",untested:string[]}"#,
        "board.select_point" => r#"{ids:string[],entered_group:string|null,untested:string[]}"#,
        "board.grab_unconnected" | "board.select_unconnected" => r#"{items:string[]}"#,
        "board.export_hyperlynx" | "board.export_specctra_dsn" => r#"{text:string,errors:string[]}"#,
        "board.export_idf" => r#"{emn:string,emp:string}"#,
        "board.export_vrml" => r#"{text:string,messages:string[]}"#,
        "board.footprint_field_table" => r#"{footprint:string,fields:{id:string,name:string,text:string,mandatory:boolean,shown:boolean,width:number,height:number,thickness:number,italic:boolean,layer:string,orientation:number,upright:boolean,x:number,y:number,knockout:boolean,mirrored:boolean}[]}"#,
        "footprint.field_table" => r#"{document:string,fields:{id:string,name:string,text:string,mandatory:boolean,shown:boolean,width:number,height:number,thickness:number,italic:boolean,layer:string,orientation:number,upright:boolean,x:number,y:number,knockout:boolean,mirrored:boolean}[]}"#,
        "board.generators" => r#"{tables:{name:string,rows:{id:string,net:string,tuning:string}[]}[]}"#,
        "board.import_layers" => r#"{format:string,layers:{name:string,auto:string,permitted:string[],required:boolean}[]}"#,
        "board.origin" => r#"{type:"grid"|"drill",point:[number,number],grid?:[number,number],drill?:[number,number]}"#,
        "item.bounding_box" => r#"{items:{id:string,x:number,y:number,width:number,height:number}[],missing:string[]}"#,
        "pad.polygon" => r#"{pads:{id:string,layer:string,on_layer:boolean,outline_count:number,outline:[number,number][]}[]}"#,
        "text.extents" => r#"{x:number,y:number,width:number,height:number,font:string,font_substituted:boolean}"#,
        "board.measure" => r#"{x:number,y:number,r:number,angle:number}"#,
        "board.migrate_3d_models_missing" => r#"{name:string,chosen:string|null,candidates:{path:string,display:string,score:number}[]}[]"#,
        "board.unresolved_wrl_references" => r#"{count:number,has_unresolved:boolean}"#,
        "board.model3d" => r#"{units:"mm",layers:{layer:"Board"|"TopCopper"|"TopPaste"|"TopSolderMask"|"BottomCopper"|"BottomPaste"|"BottomSolderMask"|"PlatedHoles"|"TopSilk"|"BottomSilk",shapes:number,triangles:number,bbox:[[number,number,number],[number,number,number]]|null,materials:{diffuse:[number,number,number],transparency:number}[]}[],models_total:number,model_files:{filename:string,count:number,references:string[]}[],model_files_omitted:number,warnings_total:number,warnings:string[]}|{units:"mm",layers:{layer:"Board"|"TopCopper"|"TopPaste"|"TopSolderMask"|"BottomCopper"|"BottomPaste"|"BottomSolderMask"|"PlatedHoles"|"TopSilk"|"BottomSilk",shapes:{material:{diffuse:[number,number,number],specular:[number,number,number],emissive:[number,number,number],ambient:number,shininess:number,transparency:number}|null,coords:[number,number,number][],normals:[number,number,number][],triangles:number[]}[]}[],models:{footprint:number,reference:string,filename:string,unspecified:boolean,dnp:boolean,rotation_axis:[number,number,number],rotation_angle:number,translation:[number,number,number],scale:[number,number,number],opacity:number}[],warnings:string[]}; the second form with args.detail"#,
        "board.multichannel_areas" => r#"Area={id:string,name:string,source:"sheet"|"component_class"|"group",components:string[]}; without args.reference: {areas:Area[]}; with it: {reference:Area,targets:(Area&{ok:boolean,error:string,reasons:string[],preview?:{skip:string}|{id:string,skip:string}|{id:string,anchor:string,old:[number,number],proposed:[number,number],skip?:string}})[],revision?:number,move?:{source:string,anchor:string,before:[number,number],after:[number,number]}}; preview,revision,move only with source+anchor+after"#,
        "board.rule_area_sources" => r#"{sources:{kind:"sheet"|"component_class"|"group",key:string,sheet_file:string,components:string[],exists:boolean}[]}"#,
        "board.net_colors" => r#"{nets:{code:number,name:string,color:[number,number,number,number],source:"net"|"netclass"}[]}"#,
        "board.net_inspector" => r#"{nets:{code:number,name:string,netclass:string,pads:number,vias:number,via_length:number,track_length:number,die_length:number,total_length:number,layers:Record<string,number>,via_delay?:number,track_delay?:number,die_delay?:number,total_delay?:number,layer_delays?:Record<string,number>}[],copper_layers:number}"#,
        "board.timing" => r#"Receiver={driver:string,receiver:string,nets:string[],state:"met"|"early"|"late"|"no_limit"|"incomplete",arrival_ps:number|null,counted_ps:number,compared_with:string|null,skew_ps:number|null,earliest_ps:number|null,latest_ps:number|null,margin_ps:number|null,why:string|null,missing:string[],assumed:string[],legs:{kind:"package"|"track"|"via"|"hole"|"part",name:string,length_mm:number,delay_ps:number}[]}; {groups:{group:{name:string,drivers:string[],receivers?:string[],through?:{part:string,pads?:[string,string],delay_ps?:number}[],reference?:string,compare:"part"|"all",max_skew_ps?:number,min_ps?:number,max_ps?:number},receivers:Receiver[],confirm:{part:string,value:string,pads:[string,string],nets:[string,string]}[],notes:string[]}[]}"#,
        "pin.swap_choices" => r#"{reference:string,total:number,swaps:{kind:"pins"|"pairs"|"gates",first:string,second:string,saves_mm:number,crossings_removed:number,basis:string,firmware:string[],pins:{net:string,from:string,to:string,function:string,pin_at_to:string}[],command:string,args:object}[],refused:{kind:"pairs"|"gates",first:string,second:string,why:string}[]}"#,
        "board.net_items" => r#"{net:string,items:{id:string,kind:"pad"|"segment"|"arc"|"via"|"zone"|"shape"}[]}"#,
        "board.nets" => r#"{nets:{code:number,name:string,pads:number,nodes:number,unconnected:number}[]}"#,
        "board.rule_preset" => r#"{preset:string,nets:string[],rules:object[],signal:object|null,kelvin_only:{first_bend:number,interlayer:number|null,pad_entry:string},entries:number,bends:number,layer_pairs:number,issues:object[],skipped:string[]}; distances in nm"#,
        "board.net_rules" => r#"{nets:{code:number,name:string,netclass:string,partner:string|null,routed:boolean,width:Answer[],clearance:Answer[],gap:Answer[],length:Answer[],impedance:{ohms:number,profile:string,class:string,pair:boolean,layers:{layer:string,width:number,gap:number}[],estimates:{layer:string,width:number,gap:number|null,result:{ohms:number,model:string,references:string[]}|{error:string}}[]}|null}[],assumed_note:string|null}; Answer={min:number|null,opt:number|null,max:number|null,unit:"nm"|"ps",rule:string,source:Source,from:{min:Source|null,opt:Source|null,max:Source|null},layers:string[],assumed_layers:string[],items:number,item:string|null,with:string[],with_count:number,checked:boolean,why_unchecked:string|null,actual:number|null}; Source={kind:"custom_rule",index:number,name:string}|{kind:"net_class",class:string,field:string}|{kind:"tuning_profile",name:string}|{kind:"board_setup",setting:string}|{kind:"item"|"other",text:string}; lengths in nanometres"#,
        "board.signal_widths" => r#"{signal:string,ohms:number,pair:boolean,netclass:string,new_class:boolean,layers:{signal_layer:string,width:number,diff_pair_gap:number}[],skipped:{layer:string,reason:string}[],stackup_from_board:boolean,thickness_mm:number,presets:{id:string,name:string}[],warnings:string[]}; widths in nanometres"#,
        "board.signal_marks" => r#"{nets:string[],marks:{kind:"width"|"gap"|"no_plane",net:string,layer:string,at:[number,number],item:string,title:string,detail:string}[],zones_unfilled:boolean}"#,
        "board.crosstalk" => r#"{noise_mv:number,noise_percent:number,receiver:string,length_mm:number,least_gap_mm:number,resistance_ohm:[number,number],inductance_nh:[number,number],mutual_inductance_nh:number,capacitance_pf:[number,number],mutual_capacitance_pf:number,used:Record<string,number>,sections:{layer:string,plane:string,plane_net:string,aggressor:[number,number][],victim:[number,number][],length_mm:number,widths_mm:[number,number],gap_mm:number,height_mm:number,epsilon_r:number}[],notes:string[],spice?:string,columns?:string[],baseline?:SignalTrace,comparison?:SignalTrace}; SignalTrace has load_ohm, reference_ohm, receiver_dc_v, receiver_peak_v, reflected_peak_v, quiet_peak_v, quiet_peak_ns and samples:number[][] in columns order. The pairs are [aggressor,victim]"#,
        "board.ratsnest" => r#"{total?:number,nets?:Record<string,number>,next_from?:number,edges:{net:string,source:{id:string,at:[number,number],pad?:string},target:{id:string,at:[number,number],pad?:string},visible:boolean}[]}"#,
        "board.netclass_assignment" | "schematic.netclass_assignment" => r#"{patterns:string[],pattern:string,netclasses:string[],candidates:string[],matching:string[]}"#,
        "board.route_selected_anchors" => r#"{anchors:{item:string,net:string,at:[number,number],other_item:string,other:[number,number]}[]}"#,
        "board.snap" => r#"{point:[number,number],snapped:"held"|"anchor"|"element"|"grid"|"none",items:string[],types:string[],untested:string[],constructed?:boolean}; constructed only when snapped="anchor""#,
        "board.statistics" => r#"format!="json": {text:string}; format="json": {metadata:{date:string,generator:string,project:string,board_name:string},board:{has_outline:boolean,width:string|null,height:string|null,area:string|null,front_component_density:string|null,back_component_density:string|null,front_copper_area:string,back_copper_area:string,min_track_clearance:string,min_track_width:string,min_drill_diameter:string,board_thickness:string,front_footprint_area:string,back_footprint_area:string,front_footprint_density:string|null,back_footprint_density:string|null},pads:Record<string,number>,vias:Record<string,number>,components:Record<string,{front:number,back:number,total:number}>,drill_holes:{count:number,shape:string,x_size:string,y_size:string,plated:boolean,source:"Pad"|"Via",start_layer:string,stop_layer:string}[]}"#,
        "board_item.edit_points" => r#"{points:[number,number][],lines:{origin:number,end:number,center:[number,number]|null}[],outline?:boolean,constrainers?:([number,number]|null)[]}; outline,constrainers absent for pads, table cells, groups, tuning patterns"#,
        "sch_item.edit_points" | "lib_shape.edit_points" => r#"{points:[number,number][],lines:{origin:number,end:number,center:[number,number]|null}[]}"#,
        "board_item.vertices" => r#"{vertices:[number,number][]}"#,
        "board_stackup.report" => r#"{report:string}"#,
        "pcb.courtyard_conflicts" => r#"{conflicts:{item:string,kind:"footprint"|"zone",outlines:[number,number][][]}[]}"#,
        "board.paste" => r#"{foil_mm:number,pads:{pads:string,copper_mm:string,coverage:number,openings:number,largest_mm2:number,area_ratio:number|null,side?:"front"|"back"}[],too_small:string[],off_pad?:number}"#,
        "zone.auto_assigned_priorities" => r#"{changed:boolean,priorities:Record<string,number>}"#,
        "tuning_profile.calculate" => r#"{width?:number,diff_pair_gap?:number,delay:number}; width for solve=width, diff_pair_gap for solve=diff_pair_gap"#,

        "calc.regulator" => r#"{r1_min_ohm:number,r1_typ_ohm:number,r1_max_ohm:number,r2_min_ohm:number,r2_typ_ohm:number,r2_max_ohm:number,vout_min_v:number,vout_typ_v:number,vout_max_v:number,tolerance_total_min_percent:number,tolerance_total_max_percent:number}"#,
        "calc.resistor_combination" => r#"{two_resistors:Combination,three_resistors:Combination|null,four_resistors:Combination|null}; Combination={resistance:{value_ohm:number,name:string,parts_ohm:number[]},error_percent:number,error_text:string}"#,
        "calc.spacing_ipc2221" => r#"{minimum_spacing_m:{B1InternalConductors:number,B2ExternalUncoatedBelow3050m:number,B3ExternalUncoatedAbove3050m:number,B4ExternalPermanentPolymerCoating:number,A5ExternalConformalCoating:number,A6ComponentLeadUncoated:number,A7ComponentLeadConformalCoating:number}}"#,
        "calc.spacing_iec60664" => r#"with inputs.overvoltage_category: {rated_impulse_withstand_voltage_v:number|null}; else {clearance_mm:number|null,creepage_mm:number|null,min_groove_width_mm:number|null}"#,
        "calc.via_size" => r#"{resistance_ohm:number,voltage_drop_v:number,power_loss_w:number,estimated_ampacity_a:number,thermal_resistance_c_per_w:number,capacitance_pf:number,rise_time_degradation_ps:number,inductance_nh:number,reactance_ohm:number,clearance_not_larger_than_pad:boolean}"#,
        "calc.track_width" => r#"{current_a:number,external:{width_m:number,area_m2:number,resistance_ohm:number,voltage_drop_v:number,power_loss_w:number},internal:{width_m:number,area_m2:number,resistance_ohm:number,voltage_drop_v:number,power_loss_w:number}}"#,
        "calc.fusing_current" => r#"{width_m:number,thickness_m:number,current_a:number,time_s:number,underestimated_for_long_fusing_time:boolean}"#,
        "calc.cable_size" => r#"{diameter_m:number,area_m2:number,resistivity_at_temperature_ohm_m:number,linear_resistance_ohm_per_m:number,max_frequency_hz:number,ampacity_a:number,resistance_dc_ohm:number,voltage_drop_v:number,dissipated_power_w:number}"#,
        "calc.wavelength" => r#"{frequency_hz:number,period_s:number,wavelength_vacuum_m:number,wavelength_medium_m:number,speed_medium_m_per_s:number}"#,
        "calc.attenuator" => r#"{error:boolean,attenuation_db:number,z_in_ohm:number,minimum_attenuation_db:number,r1_ohm:number|null,r2_ohm:number|null,r3_ohm:number|null}"#,
        "calc.transline" => r#"{converged:boolean,result:Result}; every Result has angle_rad,length_m,epsilon_eff:number,statuses:{param:string,status:"Ok"|"Warning"|"Error"}[] (coupled models: epsilon_eff_even,epsilon_eff_odd instead of epsilon_eff), plus by args.model: microstrip|stripline {z0_ohm,width_m,unit_prop_delay_ps_per_cm,conductor_loss_db,dielectric_loss_db,skin_depth_m}; coplanar|grounded_coplanar {z0_ohm,width_m,gap_m,unit_prop_delay_ps_per_cm,conductor_loss_db,dielectric_loss_db,skin_depth_m}; coupled_microstrip {z0_even_ohm,z0_odd_ohm,z_diff_ohm,width_m,spacing_m,unit_prop_delay_even_ps_per_cm,unit_prop_delay_odd_ps_per_cm,conductor_loss_even_db,conductor_loss_odd_db,dielectric_loss_even_db,dielectric_loss_odd_db,skin_depth_m}; coupled_stripline {z0_even_ohm,z0_odd_ohm,z_diff_ohm,width_m,spacing_m,unit_prop_delay_even_ps_per_cm,unit_prop_delay_odd_ps_per_cm,skin_depth_m}; twisted_pair {z0_ohm,inner_diameter_m,outer_diameter_m,conductor_loss_db,dielectric_loss_db,skin_depth_m}; coax {z0_ohm,inner_diameter_m,outer_diameter_m,conductor_loss_db,dielectric_loss_db,te_modes:string,tm_modes:string}; rect_waveguide {z0_ohm,z_field_ohm,width_a_m,height_b_m,conductor_loss_db,dielectric_loss_db,te_modes:string,tm_modes:string}; unmarked fields are number"#,
        "calc.eseries" => r#"{values_ohm:number[],mantissas:number[]}"#,
        "calc.color_code" => r#"{resistance_ohm:number,tolerance_percent:number}"#,
        "calc.board_class" => r#"{classes:{class:number,min_line_width_m:number,min_clearance_m:number,min_via_diameter_over_hole_m:number|null,min_plated_pad_diameter_over_hole_m:number|null,min_unplated_pad_diameter_over_hole_m:number|null}[]}"#,
        "calc.galvanic_corrosion" => r#"{entries:{name:string,symbol:string,potential_v:number}[],cells:{difference_mv:number,difference_mv_text:string,verdict:"SameMetal"|"WithinThreshold"|"RowIsMoreNoble"|"RowIsMoreAnodic",shade:number}[][]}"#,

        "library.list" => r#"{kind:string,libraries:{nickname:string,library_type:string,uri:string,path:string,options:string,description:string,disabled:boolean,hidden:boolean,scope:"global"|"project",table:string,exists:boolean}[],problems:{table:string,message:string}[]}"#,
        "library.items" => r#"{kind:string,library:string,total:number,offset:number,items:Item[],errors:{name:string,message:string}[],next_offset?:number}; symbol Item={name,description,keywords:string,footprint_filters:string[],derived_from:string|null,sub_library?:string,power:boolean,units,body_styles,pins:number}; footprint Item={name,description,keywords:string,pad_count,unique_pad_count:number,smd,through_hole:boolean}; errors is [] for symbols"#,
        "library.item" => r#"{kind:string,item:Item}; symbol Item={name,description,keywords:string,footprint_filters:string[],derived_from:string|null,sub_library?:string,power:boolean,units,body_styles,pins:number,lib_id,datasheet,reference,value,default_footprint:string,fields:{name:string,value:string,visible:boolean}[],unit_names:{unit:number,name:string}[],body_style_names:string[],units_locked,exclude_from_bom,exclude_from_board,exclude_from_sim:boolean,pin_list:{unit:number,body_style:number,number:string,name:string,type:string,shape:string,visible:boolean,alternates:string[],side:string}[]}; footprint Item={name,description,keywords:string,pad_count,unique_pad_count:number,smd,through_hole:boolean,lib_id,reference,value,datasheet:string,attributes:string[],layers:string[],pads:{number:string,type:string,shape:string,x,y,width,height,drill_width,drill_height:number,layers:string[]}[],models_3d:string[]}"#,
        "library.search" => r#"{total:number,hits:{lib_id:string,library:string,name:string,description:string,keywords:string,score:number,exact:boolean,pins:number}[],problems:string[],offset:number,next_offset?:number}"#,
        "component.libraries" => r#"{libraries:{name:string,path:string,format:number,categories:{id:string,title:string,fields:string[]}[],components:number,revision:string}[]}"#,
        "component.search" => r#"{total:number,offset:number,components:Component[]}; Component={id:string,category:string,status:string,value:string,description:string,symbol:string,footprint:string,datasheet:string,fields:Record<string,string>,references:{manufacturer:string,mpn:string,suppliers:{supplier:string,sku:string,url:string}[]}[],library:string}"#,
        "component.get" => r#"{id:string,category:string,status:string,value:string,description:string,symbol:string,footprint:string,datasheet:string,fields:Record<string,string>,references:{manufacturer:string,mpn:string,suppliers:{supplier:string,sku:string,url:string}[]}[],library:string}"#,
        "component.differences" => r#"{libraries:{name:string,path:string,revision:string}[],symbols:{id:string,reference:string,component:string,library:string,state:"current"|"differs"|"missing"|"draft"|"retired"|"library_not_listed",changes:{field:string,old:string,new:string}[]}[],not_linked:string[]}"#,
        "component.bom" => r#"{rows:{references:string[],quantity:number,value:string,footprint:string,manufacturer:string,mpn:string,alternates:{manufacturer:string,mpn:string}[],supplier:string,sku:string,url:string,component:string,library:string,differs:boolean}[]}"#,
        "part.search" => r#"{total:number,exact:boolean,parts:{number:string,mpn:string,manufacturer:string,package:string,category:string,description:string,datasheet:string,stock:number,basic:boolean,price:number|null,url:string}[],stale:boolean}"#,
        "part.search_online" => r#"{page:number,pages:number,lcsc_total:number|null,partreel_total:number|null,errors:string[],items:{source:string,id:string,name:string,manufacturer:string,package:string,description:string,stock:number|null,price:number|null,import_with:string}[]}"#,
        "lceda.device_search" => r#"{total:number,page:number,page_size:number,stale:boolean,items:{uuid:string,title:string,number:string,mpn:string,manufacturer:string,package:string,description:string,datasheet:string,symbol_uuid:string,footprint_uuid:string}[]}"#,
        "lceda.footprint_search" => r#"{total:number,page:number,page_size:number,stale:boolean,items:{uuid:string,title:string,description:string}[]}"#,
        "lceda.block_search" => r#"{total:number,page:number,page_size:number,stale:boolean,items:{uuid:string,name:string,description:string,library_uuid:string,tags:string[]}[]}"#,

        "design_block.libraries" => r#"{libraries:{nickname:string,path:string,description:string,scope:"global"|"project",writable:boolean,blocks:number}[],errors:string[]}"#,
        "design_block.list" => r#"{blocks:{id:string,library:string,name:string,description:string,keywords:string,has_schematic:boolean,has_board:boolean}[],errors:string[]}"#,
        "design_block.info" => r#"{id:string,library:string,name:string,description:string,keywords:string,has_schematic:boolean,has_board:boolean,fields:[string,string][],schematic_file:string|null,board_file:string|null}"#,
        "design_block.layout" => r#"{reference:[number,number]|null,boxes:[number,number,number,number][]}; box=[x,y,width,height]"#,

        "ds_item" => r#"{index:number,type:string,properties:{name:string,label:string,group:string,type:"string"|"length"|"angle"|"integer"|"bool"|"enum"|"colour",unit:"mm"|"deg"|null,choices:string[]|null,value:unknown,writable:boolean}[]}"#,
        "ds_items" => r#"{title:string,rows:({index:null,type:"Layout",count:"-",comment:string,text:string}|{index:number,kind:"line"|"rectangle"|"text"|"polygon"|"bitmap",type:string,count:string,comment:string,text:string})[]}"#,
        "ds_settings" => r#"{properties:{name:string,label:string,group:string,type:"string"|"length"|"angle"|"integer"|"bool"|"enum"|"colour",unit:"mm"|"deg"|null,choices:string[]|null,value:unknown,writable:boolean}[]}"#,
        "ds_preview" => r#"{page:string,portrait:boolean,width_mm:number,height_mm:number,page_types:string[],title:string,date:string,revision:string,company:string,comments:string[]}"#,

        "footprint.check" => r#"{document:string,markers:{code:string,title:string,severity:string,detail:string,items:string[],descriptions:string[],position:[number,number]}[]}"#,
        "footprint.copy" => r#"{footprint:string,text:string}"#,
        "footprint.export_file" => r#"{file_name:string,text:string}"#,
        "footprint.pad_table" => r#"{document:string,pads:{id:string,number:string,type:"aperture"|"through_hole"|"smd"|"connector"|"npth",shape:string|null,x:number,y:number,size_x:number|null,size_y:number|null,drill_x?:number,drill_y?:number,pad_to_die_length?:number,pad_to_die_delay?:number}[]}; shape,size_x,size_y are null when layers differ"#,
        "footprint.wizards" => r#"{wizards:{name:string,description:string,pages:string[],parameters:{key:string,page:string,name:string,unit:string,default:string,hint:string,designator:string,min:number|null,max:number|null}[]}[]}"#,
        "footprint.assignments" => r#"{components:{index:number,reference:string,value:string,footprint:string,library:string,part:string,footprint_filters:string[],pin_count:number,ids:string[],missing:boolean,pin_functions:{pin:string,function:string}[]}[],unassigned:number,libraries:{nickname:string,pinned:boolean,footprints:number}[],load_errors:{name:string,message:string}[]}"#,
        "footprint.auto_associate" => r#"{equivalences_found:number,message:string,associations:{reference:string,footprint:string}[],errors:string[],load_errors:string[]}"#,
        "footprint.candidates" => r#"{total:number,offset:number,status:string,footprints:{library:string,name:string,id:string,pads:number,keywords:string,description:string}[],next_offset?:number}"#,
        "footprint.legacy" => r#"{components:{reference:string,legacy:string,footprint:string|null,problem:"not found"|"multiple"|null}[],messages:string[]}"#,

        "lib_symbol.check" => r#"{messages:string[]}"#,
        "lib_symbol.file_symbols" => r#"{symbols:{name:string,derived:boolean,exists:boolean}[]}"#,
        "lib_symbol.items" => r#"{name:string,derived_from:string|null,unit_count:number,body_style_count:number,fields:{name:string,text:string,visible:boolean,at:[number,number]}[],items:{id:string,kind:string,unit:number,body_style:number,at:[number,number],number?:string,name?:string,type?:string,shape?:string,orientation?:string,length?:number,visible?:boolean}[]}; optional item keys only on pins"#,
        "lib_symbol.text" | "lib_item.copy" | "clipboard.copy" | "clipboard.copy_as_text" | "schematic.kicad_netlist" => r#"{text:string}"#,
        "lib_symbol.pin_table" => r#"{csv:string,pins:{id:string,number:string,name:string,type:string,shape:string,orientation:string,number_size:number,name_size:number,length:number,at:[number,number],visible:boolean,unit:number,body_style:number}[]}"#,
        "lib_pin.parse_table" => r#"{pins:{id:null,number:string,name:string,type:string,shape:string,orientation:string,number_size:number,name_size:number,length:number,at:[number,number],visible:boolean,unit:number,body_style:number}[],messages:string[]}"#,
        "lib_symbol.pin_table_text" => r#"{csv:string}"#,
        "symbol.library_links" => r#"{rows:{lib_id:string,references:string,orphan:boolean,candidates:string[]}[]}"#,
        "symbol_library.fields_table" => r#"{columns:{name:string,label:string,show:boolean,check:boolean,generated:boolean}[],rows:{symbol:string,values:Record<string,string>}[]}"#,

        "circuit.copy" => r#"{schematic:string,board:string,references:string[],footprints:number,tracks:number,left_out:number}"#,
        "project.rescue_candidates" => r#"{candidates:{symbol:string,new_symbol:string,action:string,instances:{reference:string,value:string}[]}[]}"#,
        "sch.bom_generator" => r#"{ok:boolean,name:string,command:string,info:string,file:string,searched:string[]}"#,
        "sch.bom_netlist" => r#"{xml:string,duplicate_sheet_names:boolean,base:string,project_dir:string}"#,
        "schematic.bus_migrations" => r#"{migrations:{sheet:number,path:string,labels:{id:string,text:string}[],proposals:string[],driver_at:[number,number]}[]}; driver_at in 100 nm units"#,
        "schematic.connection_at" => r#"{net:string}"#,
        "schematic.drag_net_collision" => r#"{collisions:{at:[number,number],radius:number}[],disconnections:{a:[number,number],b:[number,number],radius:number}[]}"#,
        "schematic.expand_connection" => r#"{stop:"junction"|"pin"|"never"|null,items:string[],pins:{symbol:string,pin:string,uuid:string}[]}"#,
        "schematic.item_name" => r#"{name:string|null}"#,
        "schematic.net_navigator" => r#"{root:string,single_net:boolean,selection_net:string,nets:{name:string,net:string,expanded:boolean,sheets:{path:string,sheet:number,items:{text:string,id:string,parent:string|null,sheet:number,at:[number,number]}[]}[]}[],error?:string}; at in 100 nm units"#,
        "schematic.update_symbol_fields" => r#"{names:string[]}"#,
        "sheet.drop_target" => r#"{sheet:string|null,body:[number,number,number,number]|null}; body=[left,top,right,bottom] in 100 nm units"#,
        "sheet.pin_sync" => r#"{matched:{label:string,pin:string,text:string,shape:string}[],labels:{id:string,text:string,shape:string}[],pins:{id:string,text:string,shape:string}[]}; labels,pins are the unmatched ones"#,

        "setup" => r#"without page {pages:string[]}, by args.page: text_variables {variables:Record<string,string>}; net_classes {classes:{name:string,clearance,track_width,via_diameter,via_drill,microvia_diameter,microvia_drill,diff_pair_width,diff_pair_gap:number|null,tuning_profile:string,pcb_color:string,wire_width,bus_width:number|null,schematic_color:string,line_style:number|null}[],patterns:{pattern:string,netclass:string}[]}; board_severities|schematic_severities {rules:{heading:string|null,key:string,title:string,severity:string,pin_map?:true}[]}; constraints {min_clearance,min_track_width,min_connection,min_via_annular_width,min_via_diameter,min_hole_clearance,min_copper_edge_clearance,min_groove_width,min_through_hole_diameter,min_hole_to_hole,min_microvia_diameter,min_microvia_drill,min_silk_clearance,min_text_height,min_text_thickness,max_error,min_resolved_spokes:number,zones_allow_external_fillets,use_height_for_length_calcs:boolean}; predefined_sizes {track_widths:number[],via_dimensions:{diameter:number,drill:number|null}[],diff_pair_dimensions:{width:number,gap:number|null,via_gap:number|null}[]}; teardrops {round,rect,track:{max_length,max_width,length_ratio,width_ratio,width_to_size_filter_ratio:number,curved_edges,allow_two_tracks:boolean,prefer_zone_connection?:boolean}} (no prefer_zone_connection on track); tuning_patterns {single_track,diff_pair,diff_pair_skew:{min_amplitude,max_amplitude,spacing,corner_radius_percentage:number,corner_style:"fillet"|"chamfer",single_sided:boolean}}; mask_paste {solder_mask_expansion,solder_mask_min_width,solder_mask_to_copper_clearance,solder_paste_margin,solder_paste_margin_ratio:number,tent_vias_front,tent_vias_back,allow_soldermask_bridges_in_fps:boolean}; board_formatting {dash_ratio,gap_ratio:number,style_fp_fields,style_fp_text,style_fp_shapes,style_fp_dimensions,style_fp_barcodes:boolean}; component_classes {sheet_component_classes:boolean,assignments:{component_class:string,match_all:boolean,conditions:{type:string,primary:string,secondary:string}[]}[]}; board_layers {layers:{id:string,name:string,type:string|null,enabled:boolean,mandatory:boolean}[]}; board_defaults Record<board_defaults.set argument,number|boolean>; board_stackup {items:[]}|{copper_layers:number,impedance_controlled:boolean,items:{type:string,layer:string|null,name:string,copper_index:number|null,dielectric_id:number|null,type_name:string,enabled:boolean,sublayers:{material:string,thickness:number,locked:boolean,color:string,epsilon_r:number,loss_tangent:number}[]}[]}; board_finish {}|{finish:string,edge_connector:string,edge_plating:boolean}; zone_hatch_offsets {layers:{layer:string,name:string,offset:[number,number]|null}[]}; tuning_profiles {layers:{layer:string,name:string}[],profiles:{name:string,type:"single"|"differential",target_impedance:number,enable_time_domain_tuning:boolean,via_prop_delay:number,tracks:{signal_layer,top_reference_layer,bottom_reference_layer:string|null,width,diff_pair_gap,delay:number}[],via_overrides:{signal_layer_from,signal_layer_to,via_layer_from,via_layer_to:string|null,delay:number}[]}[]}; schematic_formatting {default_text_size,default_line_thickness,pin_symbol_size,connection_grid_size,text_offset_ratio,label_size_ratio,overbar_offset_ratio,dashed_lines_dash_length_ratio,dashed_lines_gap_length_ratio,junction_size_choice,hop_over_size_choice,operating_point_overlay_v_precision,operating_point_overlay_i_precision:number,intersheets_ref_show,intersheets_ref_own_page,intersheets_ref_short:boolean,intersheets_ref_prefix,intersheets_ref_suffix,operating_point_overlay_v_range,operating_point_overlay_i_range:string}; schematic_annotation {unit_notation,sort_order,method,start_number:number,reuse_designators:boolean}; field_name_templates {templates:{name:string,visible:boolean,url:boolean}[]}; pin_map {pin_map:number[][]}; bus_aliases {aliases:{name:string,members:string[]}[]}; bom_presets {bom_presets:unknown,bom_fmt_presets:unknown,bom_fmt_settings:{name,field_delimiter,string_delimiter,ref_delimiter,ref_range_delimiter:string,keep_tabs,keep_line_breaks:boolean},bom_export_filename:string}; plot_settings {board_only:true}|{format?:"gerber"|"post"|"svg"|"dxf"|"pdf",layers,layers_to_include_on_all_layers:string[],output_directory:string,drill_shape:"none"|"small"|"full",scale_selection:number,dnp:"show"|"hide"|"crossout",black_and_white:boolean,gerber_precision,svg_precision:number,dxf_units:"in"|"mm",plot_drawing_sheet,subtract_solder_mask_from_silk,sketch_pads_on_fab_layers,plot_pad_numbers,use_drill_origin,mirror,negative,use_x2_format,include_netlist_attributes,use_protel_file_extension,create_gerber_job_file,disable_aperture_macros,fit_page_to_board,polygon_mode,single_file,pdf_metadata,front_fp_property_popups,back_fp_property_popups,force_a4:boolean}; layer_presets {presets:{name:string,activeLayer:number,flipBoard:boolean,layers:number[],renderLayers:string[]}[]}; viewports {viewports_2d:{name:string,x:number,y:number,w:number,h:number}[],viewports_3d:{name:string,xx,xy,xz,xw,yx,yy,yz,yw,zx,zy,zz,zw,wx,wy,wz,ww:number}[]}; title_block {board_only:true}|{title,date,revision,company,comment1,comment2,comment3,comment4,comment5,comment6,comment7,comment8,comment9:string}; custom_rules {text:string,exists:boolean}"#,

        "sim.run" => r#"{traces:{command:string,type:string,signal:string,vector:string,x_axis:string,y_unit:"rad"|"V"|"A"|"W"|"",sweeps:number,sweep_size:number|null,run_labels:string[],x:number[],y:number[]}[],csv:string|null,measurements:{row:number,expr:string,units:string|null,value:number|null,format:string,text:string}[],problems:string[],tuner_messages:string[],command:string,type:string,analysis:string,plot:string,plot_name:string|null,points:number|null,x_axis:string,vectors:string[],signals:string[],operating_points:{signal:string,key:string,vector:string,value:number,text:string}[],integrated_noise:{vector:string,value:number}[],netlist:string,log:string}"#,
        "sim.trace" => r#"{command:string,type:string,signal:string,vector:string,x_axis:string,y_unit:"rad"|"V"|"A"|"W"|"",sweeps:number,sweep_size:number|null,run_labels:string[],x:number[],y:number[]}"#,
        "sim.signals" => r#"{command:string,type:string,signals:string[]}"#,
        "sim.probe" => r#"{kind:"current",signal:string|null,reference:string}|{kind:"voltage",signal:string|null}"#,
        "sim.tuner" => r#"{reference:string,value:number,min:number,max:number}"#,
        "sim.ngspice" => r#"{found:boolean,path:string|null,problem:string|null}"#,
        "sim.model_editor" | "sim.library_model_editor" => r#"{session:{fields:{name:string,text:string}[],memory:{type:number,fields:{name:string,text:string}[]}[],stored:boolean,library:boolean,pins:string[]|null,embedded:{name:string,data:string,hash:string}[]},view:{reference:string,source:"library"|"builtin",devices:{device:string,description:string,selected:boolean}[],types:{index:number,description:string,selected:boolean}[],groups:{title:string,expanded:boolean,params:{name:string,label:string,value:string,unit:string,default:string,kind:string,choices:string[]}[]}[],pins:{pin:string,name:string,label:string,model_pin:number|null}[],model_pins:string[],code:string,subckt:string,stored_in_value:boolean,store_label:string,store_enabled:boolean,library:{path:string,resolved:string,models:string[],descriptions:(string|null)[],model:string},ibis:null|{component:string,pins:{number:string,label:string,selected:boolean}[],models:string[],model:string,can_diff:boolean,diff:boolean,waveforms:{index:number,description:string,selected:boolean}[]},raw_spice:boolean,message:string}}"#,
        "sim.workbook" => r#"{message:string|null,tabs:{tab:number,analysis:string,command:string,options:number,saved_cursors?:(number|null)[],saved_cursor_signals?:(string|null)[],traces?:{signal:string,vector:string,trace_type:number,x?:number[],y?:number[]}[],measurements?:{expr:string,format:string,value?:string}[],plot_setup?:{dotted:boolean,grid:boolean,legend:boolean,margins:{top:number,right:number,bottom:number,left:number},fixed:([number,number]|null)[]},x_axis?:string,cursors?:{cursor:string,signal:string,x:string,y:string}[],log?:string}[],user_defined_signals:string[],cursor_formats:{x:string,y:string}[],workbook:string}; x,y,value,x_axis,cursors,log only with run"#,
        "sim.workbook_text" => r#"{workbook:string}"#,
        "sim.command_form" => r#"{title:string,new_tab:boolean,types:{page:string,label:string}[],page:string,fields:Record<string,unknown>,nets:string[],sources:{V:string[],I:string[],R:string[],TEMP:string[]},noise_sources:string[],directives:string}"#,
        "sim.command_build" => r#"{command:string,type:string}"#,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::query_returns;
    use crate::core::Engine;

    fn split(text: &str, separator: char) -> Vec<&str> {
        let (mut depth, mut start, mut parts) = (0_i32, 0, Vec::new());
        for (at, c) in text.char_indices() {
            match c {
                '{' | '[' | '(' | '<' => depth += 1,
                '}' | ']' | ')' | '>' => depth -= 1,
                c if c == separator && depth == 0 => {
                    parts.push(&text[start..at]);
                    start = at + 1;
                }
                _ => {}
            }
        }
        parts.push(&text[start..]);
        parts
    }

    fn holds(value: &Value, shape: &str, at: &str) {
        let options = split(shape, '|');
        if value.is_null() && options.contains(&"null") {
            return;
        }
        let kinds: Vec<&str> = options.into_iter().filter(|kind| *kind != "null").collect();
        let [shape] = kinds.as_slice() else { return };
        if let Some(element) = shape.strip_suffix("[]") {
            let items = value.as_array().unwrap_or_else(|| panic!("{at} is not an array: {value}"));
            if let Some(first) = items.first() {
                holds(first, element, at);
            }
            return;
        }
        let Some(fields) = shape.strip_prefix('{').and_then(|shape| shape.strip_suffix('}')) else { return };
        let object = value.as_object().unwrap_or_else(|| panic!("{at} is not an object: {value}"));
        let mut listed = Vec::new();
        for field in split(fields, ',') {
            let (name, kind) = field.split_once(':').unwrap_or_else(|| panic!("{at}: field without a type: {field}"));
            let (name, optional) = name.strip_suffix('?').map_or((name, false), |name| (name, true));
            match object.get(name) {
                Some(held) => holds(held, kind, &format!("{at}.{name}")),
                None => assert!(optional, "{at}.{name} is listed and was not returned"),
            }
            listed.push(name);
        }
        for name in object.keys() {
            assert!(listed.contains(&name.as_str()), "{at}.{name} was returned and is not listed");
        }
    }

    #[test]
    fn the_listed_keys_are_the_keys_that_the_engine_returns() {
        let engine = Engine::empty();
        let calls = [
            ("summary", json!({})),
            ("history", json!({})),
            ("components", json!({})),
            ("nets", json!({})),
            ("variants", json!({})),
            ("board.measure", json!({ "from": [0, 0], "to": [3_000_000, 4_000_000] })),
            ("text.extents", json!({ "text": "R1" })),
            ("calc.attenuator", json!({})),
            ("calc.track_width", json!({})),
            ("calc.via_size", json!({})),
            ("calc.cable_size", json!({})),
            ("calc.board_class", json!({})),
            ("calc.eseries", json!({ "series": "E24" })),
            ("calc.galvanic_corrosion", json!({})),
            ("footprint.wizards", json!({})),
        ];
        for (name, args) in calls {
            let value = engine.query(name, &args).unwrap_or_else(|error| panic!("{name}: {error}"));
            holds(&value, query_returns(name).expect(name), name);
        }
    }
}
