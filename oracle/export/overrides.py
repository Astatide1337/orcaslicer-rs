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
def pick(rng, most):
    out = {}
    for key in rng.sample(sorted(OPTIONS), rng.randint(1, most)):
        v = OPTIONS[key]
        out[key] = f'{rng.uniform(*v):.2f}' if isinstance(v, tuple) else rng.choice(v)
    out['support_type'] = out.get('support_type', 'normal(auto)')
    return out
