"""Settings that a corpus case may change. Each entry is a key and its values; b = on or off, (a, b) = a number."""
B = ['0', '1']
E = lambda s: s.split('|')
OPTIONS = {
 'gap_fill_target': E('everywhere|topbottom|nowhere'), 'counterbore_hole_bridging': E('none|partiallybridge|sacrificiallayer'),
 'brim_type': E('auto_brim|brim_ears|outer_only|inner_only|outer_and_inner|no_brim'), 'brim_width': (0, 8), 'brim_object_gap': (0, .5),
 'enable_extra_bridge_layer': E('disabled|external_bridge_only|internal_bridge_only|apply_to_all'),
 'dont_filter_internal_bridges': E('disabled|limited|nofilter'),
 'ensure_vertical_shell_thickness': E('none|ensure_critical_only|ensure_moderate|ensure_all'),
 'top_surface_pattern': E('monotonic|monotonicline|rectilinear|alignedrectilinear|concentric|hilbertcurve|archimedeanchords|octagramspiral'),
 'bottom_surface_pattern': E('monotonic|monotonicline|rectilinear|alignedrectilinear|concentric|hilbertcurve|archimedeanchords|octagramspiral'),
 'internal_solid_infill_pattern': E('monotonic|monotonicline|rectilinear|alignedrectilinear|concentric'),
 'wall_sequence': E('inner wall/outer wall|outer wall/inner wall|inner-outer-inner wall'), 'wall_direction': E('ccw|cw'), 'wall_loops': E('0|1|2|3|4|5'),
 'sparse_infill_pattern': E('rectilinear|alignedrectilinear|zigzag|crosszag|lockedzag|line|grid|triangles|tri-hexagon|cubic|adaptivecubic|quartercubic|supportcubic|lightning|honeycomb|3dhoneycomb|lateral-honeycomb|lateral-lattice|crosshatch|tpmsd|tpmsfk|gyroid|concentric|hilbertcurve|archimedeanchords|octagramspiral'),
 'sparse_infill_density': E('0%|5%|10%|15%|25%|40%|100%'), 'infill_direction': (0, 180), 'infill_wall_overlap': E('0%|15%|30%'), 'infill_combination': B,
 'enable_arc_fitting': E('disabled|enabled|sparse_infill'), 'ironing_type': E('no ironing|top|topmost|solid'), 'ironing_pattern': E('rectilinear|concentric'),
 'seam_position': E('nearest|aligned|aligned_back|back|random'), 'seam_slope_type': E('none|external|all'), 'seam_slope_conditional': B,
 'seam_slope_entire_loop': B, 'seam_slope_inner_walls': B, 'seam_gap': E('0|10%|0.3'), 'staggered_inner_seams': B,
 'draft_shield': E('disabled|enabled'), 'skirt_type': E('combined|perobject'), 'skirt_loops': E('0|1|3'), 'skirt_height': E('1|2|5'), 'skirt_distance': (1, 6),
 'min_skirt_length': E('0|50|200'), 'skirt_start_angle': (-180, 180),
 'slicing_mode': E('regular|even_odd|close_holes'), 'wall_generator': E('classic|arachne'),
 'enable_support': B, 'support_type': E('normal(auto)|normal(manual)'), 'support_base_pattern': E('default|rectilinear|rectilinear-grid|honeycomb|lightning|hollow'),
 'support_interface_pattern': E('auto|rectilinear|concentric|rectilinear_interlaced|grid'), 'support_style': E('default|grid|snug'),
 'support_on_build_plate_only': B, 'support_threshold_angle': E('0|20|45|70'), 'support_interface_top_layers': E('0|1|2|4'),
 'support_interface_bottom_layers': E('-1|0|2'), 'support_top_z_distance': E('0|0.1|0.2|0.35'), 'support_bottom_z_distance': E('0|0.2|0.3'),
 'support_object_xy_distance': (.1, 1.2), 'independent_support_layer_height': B, 'support_ironing': B, 'support_expansion': (-.5, 1),
 'support_interface_loop_pattern': B, 'support_remove_small_overhang': B, 'support_angle': (0, 90), 'support_base_pattern_spacing': (0, 5),
 'enforce_support_layers': E('0|3'), 'raft_layers': E('0|1|3|5'), 'raft_first_layer_expansion': (0, 4), 'raft_contact_distance': E('0|0.1|0.25'),
 'reduce_crossing_wall': B, 'max_travel_detour_distance': E('0|5|50%'), 'only_one_wall_top': B, 'only_one_wall_first_layer': B, 'extra_perimeters_on_overhangs': B,
 'overhang_reverse': B, 'overhang_reverse_internal_only': B, 'bridge_no_support': B, 'thick_bridges': B, 'thick_internal_bridges': B,
 'gcode_add_line_number': B, 'gcode_comments': B, 'interface_shells': B, 'small_area_infill_flow_compensation': B, 'reduce_infill_retraction': B,
 'gcode_label_objects': B, 'exclude_object': B, 'make_overhang_printable': B, 'detect_overhang_wall': B, 'alternate_extra_wall': B, 'unsupported_wall_last': B,
 'role_based_wipe_speed': B, 'wipe_on_loops': B, 'wipe_inward': B, 'wipe_before_external_loop': B, 'spiral_mode': ['0', '0', '1'], 'spiral_mode_smooth': B,
 'detect_thin_wall': B, 'hole_to_polyhole': B, 'hole_to_polyhole_twisted': B, 'detect_narrow_internal_solid_infill': B, 'precise_outer_wall': B,
 'slow_down_layers': E('0|1|4'), 'bottom_shell_layers': E('0|1|3|5'), 'top_shell_layers': E('0|1|3|5'), 'bottom_shell_thickness': E('0|0.8'), 'top_shell_thickness': E('0|1'),
 'bridge_angle': E('0|30'), 'bridge_flow': (.7, 1.3), 'bridge_density': E('60%|100%'), 'top_surface_density': E('0%|50%|100%'), 'minimum_sparse_infill_area': E('0|15|60'),
 'layer_height': E('0.12|0.16|0.2|0.24|0.28'), 'initial_layer_print_height': E('0.2|0.25|0.3'), 'line_width': E('0|0.42|0.5|110%'), 'outer_wall_line_width': E('0|0.4|0.45'),
 'sparse_infill_line_width': E('0|0.45|0.6'), 'infill_anchor': E('0|400%|5'), 'infill_anchor_max': E('0|12|50'), 'resolution': E('0|0.01|0.05'),
 'elefant_foot_compensation': E('0|0.1|0.3'), 'elefant_foot_compensation_layers': E('1|3'), 'xy_hole_compensation': (-.2, .2), 'xy_contour_compensation': (-.2, .2),
 'max_volumetric_extrusion_rate_slope': E('0|0|200|600'), 'extrusion_rate_smoothing_external_perimeter_only': B, 'accel_to_decel_enable': B,
 'z_offset': (-.1, .1), 'slice_closing_radius': E('0|0.049|0.2'), 'print_flow_ratio': (.9, 1.1), 'min_width_top_surface': E('0|300%'),
 'filter_out_gap_fill': E('0|1'), 'zaa_enabled': B, 'symmetric_infill_y_axis': B, 'infill_shift_step': E('0|0.4'),
}
FILAMENTS = E('outer_wall_filament_id|inner_wall_filament_id|sparse_infill_filament_id|internal_solid_filament_id|top_surface_filament_id|bottom_surface_filament_id|support_filament|support_interface_filament')
def tools(rng, count):
    """Options that matter when the filament changes."""
    each = lambda values: ','.join(rng.choice(values) for _ in range(count))
    keys = 'current_extruder|previous_extruder|next_extruder|old_filament_temp|new_filament_temp|toolchange_count|layer_num|layer_z|toolchange_z|max_layer_z|x_after_toolchange|y_after_toolchange|z_after_toolchange|first_flush_volume|flush_length|flush_length_1|flush_length_2|flush_length_4|old_filament_e_feedrate|new_filament_e_feedrate|old_retract_length|new_retract_length|old_retract_length_toolchange|new_retract_length_toolchange|travel_point_1_x|travel_point_3_y|outer_wall_volumetric_speed|new_extruder_retracted_length|filament_retract_length_nc|relative_e_axis|total_toolchanges|initial_tool|initial_no_support_tool|filament_tower_interface_print_temp|extruded_volume_total|is_extruder_used[1]|current_hotend|next_hotend|old_extruder_variant'.split('|')
    # Real line ends: the command line takes the letters \\n for what they are.
    template = lambda: '; ' + ' '.join('{%s}' % k for k in rng.sample(keys, 12))
    out = {
        'single_extruder_multi_material': rng.choice(B), 'ooze_prevention': rng.choice(B), 'standby_temperature_delta': rng.choice(['0', '-5', '-30']),
        'idle_temperature': each(['0', '0', '150']), 'filament_soluble': each(B), 'filament_is_support': each(['0', '0', '1']), 'support_interface_not_for_body': rng.choice(B),
        'manual_filament_change': rng.choice(['0', '0', '1']), 'fan_kickstart': rng.choice(['0', '0.5']), 'fan_speedup_time': rng.choice(['0', '0.7', '-0.4']),
        'change_filament_gcode': rng.choice(['', template(), template() + '\nT{next_extruder}', template() + '\nT{next_extruder}\nT-1', template() + '\nT+{next_extruder}', template() + '\nG1 Z{max_layer_z + 3} F600']),
        'use_relative_e_distances': rng.choice(B), 'enable_pressure_advance': each(B), 'pressure_advance': each(['0.02', '0.045']),
        'retract_length_toolchange': rng.choice(['0', '2', '10']), 'retract_restart_extra_toolchange': rng.choice(['0', '0', '0.3']), 'nozzle_temperature': each(['205', '215', '210']),
        'filament_end_gcode': None, 'first_layer_print_sequence': rng.choice(['0', ','.join(map(str, rng.sample(range(1, count + 1), count)))]), 'bed_temperature_formula': rng.choice(['by_first_filament', 'by_highest_temp']),
        'activate_chamber_temp_control': each(B), 'support_chamber_temp_control': rng.choice(B), 'chamber_temperature': each(['0', '40', '50']), 'slow_down_layer_time': each(['4', '12']),
        'wipe': rng.choice(B), 'enable_support': rng.choice(B), 'time_lapse_gcode': rng.choice(['', '; photo {layer_num} {most_used_physical_extruder_id}']),
    }
    return {k: out[k] for k in rng.sample(sorted(out), rng.randint(3, 14)) if out[k] is not None}
def tower(rng, count, bed):
    """Options of the prime tower, and a place for it near a corner of the bed."""
    each = lambda values: ','.join(rng.choice(values) for _ in range(count))
    keys = 'has_wipe_tower|wipe_tower_wait_pos_x|wipe_tower_wait_pos_y|wipe_tower_wait_pos_valid|wipe_tower_center_pos_x|total_toolchanges|has_single_extruder_multi_material_priming|is_prime_tower_interface|wipe_avoid_perimeter|wipe_avoid_pos_x|new_filament_temp|flush_length|first_flush_volume|toolchange_z|layer_z|x_after_toolchange|y_after_toolchange|z_after_toolchange|temperature[next_extruder]|filament_cooling_before_tower[1]'.split('|')
    template = lambda: '; ' + ' '.join('{%s}' % k for k in rng.sample(keys, 10))
    out = {
        'single_extruder_multi_material': rng.choice(B), 'single_extruder_multi_material_priming': rng.choice(B), 'purge_in_prime_tower': rng.choice(B), 'enable_filament_ramming': rng.choice(B),
        'prime_tower_width': rng.choice(['20', '35', '60']), 'prime_volume': rng.choice(['10', '45', '80']), 'prime_tower_brim_width': rng.choice(['-1', '0', '3', '6.5']), 'wipe_tower_rotation_angle': rng.choice(['0', '90', '33', '-120']),
        'wipe_tower_wall_type': rng.choice(['rectangle', 'cone', 'rib']), 'wipe_tower_cone_angle': rng.choice(['0', '15', '30']), 'wipe_tower_extra_spacing': rng.choice(['100%', '120%', '150%']), 'wipe_tower_extra_flow': rng.choice(['100%', '130%']),
        'wipe_tower_rib_width': rng.choice(['4', '8']), 'wipe_tower_extra_rib_length': rng.choice(['-3', '0', '5']), 'wipe_tower_fillet_wall': rng.choice(B), 'wipe_tower_max_purge_speed': rng.choice(['30', '90']), 'wipe_tower_bridging': rng.choice(['5', '10']),
        'wipe_tower_no_sparse_layers': rng.choice(B), 'wipe_tower_sparse_layers_combination': rng.choice(B), 'wipe_tower_filament': str(rng.randint(0, count)), 'timelapse_type': rng.choice(['0', '0', '1']),
        'flush_into_infill': rng.choice(B), 'flush_into_objects': rng.choice(['0', '0', '1']), 'flush_into_support': rng.choice(B), 'enable_tower_interface_features': rng.choice(B), 'enable_tower_interface_cooldown_during_tower': rng.choice(B),
        'filament_tower_interface_print_temp': each(['-1', '225', '230']), 'filament_tower_interface_purge_volume': each(['10', '20']), 'wait_for_temp_on_wipe_tower': rng.choice(B), 'tool_change_on_wipe_tower': rng.choice(B), 'prime_tower_skip_points': rng.choice(B),
        'filament_multitool_ramming': each(B), 'filament_multitool_ramming_volume': each(['5', '10']), 'filament_minimal_purge_on_wipe_tower': each(['0', '5', '15']), 'filament_type': each(['PLA', 'PLA', 'PETG']) if count > 3 else None,
        'filament_cooling_moves': each(['0', '2', '4']), 'filament_toolchange_delay': each(['0', '1.5']), 'filament_stamping_distance': each(['0', '10']), 'high_current_on_filament_swap': rng.choice(B), 'extra_loading_move': rng.choice(['0', '-2', '3']),
        'cooling_tube_retraction': rng.choice(['0', '40', '91.5']), 'parking_pos_retraction': rng.choice(['50', '92']), 'extruder_offset': None, 'flush_volumes_matrix': ','.join('0' if i == j else str(rng.choice([80, 150, 280])) for i in range(count) for j in range(count)),
        'change_filament_gcode': rng.choice(['', template(), template() + '\nT{next_extruder}', template() + '\nG1 X20 Y20 F6000\nT{next_extruder}', 'G1 Z{max_layer_z + 3} F600\n' + template()]), 'z_hop_types': each(['Auto Lift', 'Normal Lift', 'Spiral Lift', 'Slope Lift']), 'reduce_crossing_wall': rng.choice(B),
    }
    out = {k: out[k] for k in rng.sample(sorted(out), rng.randint(3, 22)) if out[k] is not None}
    points = [tuple(map(float, p.split('x'))) for p in bed]; low = [min(p[i] for p in points) for i in range(2)]; size = [max(p[i] for p in points) - low[i] for i in range(2)]
    # Round beds have no corners.
    x, y = [low[i] + size[i] * rng.uniform(.12, .3) for i in range(2)]
    out.update(wipe_tower_x=f'{x:.3f}', wipe_tower_y=f'{y:.3f}', use_relative_e_distances='1', wipe_tower_type=rng.choice(TOWERS))
    return out
TOWERS = ['type1', 'type2']
def pick(rng, most):
    out = {}
    for key in rng.sample(sorted(OPTIONS), rng.randint(1, most)):
        v = OPTIONS[key]
        out[key] = f'{rng.uniform(*v):.2f}' if isinstance(v, tuple) else rng.choice(v)
    out['support_type'] = out.get('support_type', 'normal(auto)')
    return out
# Settings of a printer that a filament can replace.
RETRACTION = ['filament_' + k for k in 'deretraction_speed|long_retractions_when_cut|retract_after_wipe|retract_before_wipe|retract_length_toolchange|retract_lift_above|retract_lift_below|retract_lift_enforce|retract_restart_extra|retract_restart_extra_toolchange|retract_when_changing_layer|retraction_distances_when_cut|retraction_length|retraction_minimum_travel|retraction_speed|travel_slope|wipe|wipe_distance|z_hop|z_hop_types'.split('|')]
