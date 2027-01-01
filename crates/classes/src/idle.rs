// SPDX-License-Identifier: MIT
//! What a scene may hold and no part of the engine reads yet, by the class that declares it.
//!
//! The test below looks for every name in the engine's own sources, so a property leaves this list
//! in the change that makes it work. `ORBE_BLESS=1 cargo test -p orbe-classes` writes it anew.

/// Sorted by class; the names are in the order of the class table.
pub(crate) const IDLE: &[(&str, &[&str])] = &[
    (
        "AcceptDialog",
        &[
            "dialog_hide_on_ok",
            "dialog_close_on_escape",
            "dialog_autowrap",
        ],
    ),
    ("AimModifier3D", &["setting_count"]),
    ("AnimatableBody2D", &["sync_to_physics"]),
    ("AnimatableBody3D", &["sync_to_physics"]),
    ("AnimatedSprite2D", &["sprite_frames", "frame_progress"]),
    ("AnimatedSprite3D", &["sprite_frames", "frame_progress"]),
    (
        "AnimationMixer",
        &[
            "deterministic",
            "reset_on_save",
            "root_node",
            "root_motion_track",
            "root_motion_local",
            "audio_max_polyphony",
            "callback_mode_process",
            "callback_mode_method",
            "callback_mode_discrete",
        ],
    ),
    (
        "AnimationPlayer",
        &[
            "playback_auto_capture",
            "playback_auto_capture_duration",
            "playback_auto_capture_transition_type",
            "playback_auto_capture_ease_type",
            "movie_quit_on_finish",
        ],
    ),
    ("AnimationTree", &["advance_expression_base_node"]),
    (
        "Area2D",
        &[
            "priority",
            "angular_damp_space_override",
            "audio_bus_override",
            "audio_bus_name",
        ],
    ),
    (
        "Area3D",
        &[
            "priority",
            "angular_damp_space_override",
            "wind_force_magnitude",
            "wind_attenuation_factor",
            "wind_source_path",
            "audio_bus_override",
            "audio_bus_name",
            "reverb_bus_enabled",
            "reverb_bus_name",
            "reverb_bus_amount",
            "reverb_bus_uniformity",
        ],
    ),
    ("AreaLight3D", &["area_texture"]),
    ("AudioListener3D", &["doppler_tracking"]),
    (
        "AudioStreamPlayer",
        &["volume_db", "pitch_scale", "mix_target", "playback_type"],
    ),
    (
        "AudioStreamPlayer2D",
        &["volume_db", "pitch_scale", "area_mask", "playback_type"],
    ),
    (
        "AudioStreamPlayer3D",
        &[
            "volume_db",
            "max_db",
            "pitch_scale",
            "area_mask",
            "playback_type",
            "emission_angle_enabled",
            "emission_angle_degrees",
            "emission_angle_filter_attenuation_db",
            "attenuation_filter_cutoff_hz",
            "attenuation_filter_db",
            "doppler_tracking",
        ],
    ),
    ("BackBufferCopy", &["copy_mode"]),
    (
        "BaseButton",
        &[
            "action_mode",
            "button_mask",
            "keep_pressed_outside",
            "button_group",
            "shortcut",
            "shortcut_feedback",
            "shortcut_in_tooltip",
        ],
    ),
    (
        "BoneAttachment3D",
        &[
            "override_pose",
            "use_external_skeleton",
            "external_skeleton",
        ],
    ),
    (
        "BoneTwistDisperser3D",
        &["mutable_bone_axes", "setting_count"],
    ),
    (
        "Button",
        &[
            "autowrap_trim_flags",
            "vertical_icon_alignment",
            "text_direction",
            "language",
        ],
    ),
    (
        "CPUParticles2D",
        &[
            "emitting",
            "preprocess",
            "randomness",
            "use_fixed_seed",
            "fixed_fps",
            "fract_delta",
            "draw_order",
            "split_scale",
            "scale_curve_x",
            "scale_curve_y",
        ],
    ),
    (
        "CPUParticles3D",
        &[
            "emitting",
            "preprocess",
            "randomness",
            "use_fixed_seed",
            "fixed_fps",
            "fract_delta",
            "visibility_aabb",
            "draw_order",
            "emission_ring_cone_angle",
            "particle_flag_rotate_y",
            "particle_flag_disable_z",
            "flatness",
            "split_scale",
            "scale_curve_x",
            "scale_curve_y",
            "scale_curve_z",
        ],
    ),
    (
        "CSGPolygon3D",
        &[
            "spin_degrees",
            "spin_sides",
            "path_node",
            "path_interval_type",
            "path_interval",
            "path_simplify_angle",
            "path_rotation",
            "path_rotation_accurate",
            "path_local",
            "path_continuous_u",
            "path_u_distance",
            "path_joined",
        ],
    ),
    (
        "CSGShape3D",
        &[
            "autosmooth",
            "smoothing_angle",
            "calculate_tangents",
            "collision_priority",
        ],
    ),
    (
        "Camera2D",
        &[
            "anchor_mode",
            "ignore_rotation",
            "process_callback",
            "limit_smoothed",
            "rotation_smoothing_enabled",
            "rotation_smoothing_speed",
            "editor_draw_screen",
            "editor_draw_limits",
            "editor_draw_drag_margin",
        ],
    ),
    (
        "Camera3D",
        &[
            "keep_aspect",
            "environment",
            "compositor",
            "doppler_tracking",
            "frustum_offset",
        ],
    ),
    (
        "CanvasGroup",
        &["fit_margin", "clear_margin", "use_mipmaps"],
    ),
    (
        "CanvasItem",
        &[
            "top_level",
            "clip_children",
            "oversampling_with_scale",
            "light_mask",
            "visibility_layer",
            "use_parent_material",
        ],
    ),
    (
        "CanvasLayer",
        &["follow_viewport_enabled", "follow_viewport_scale"],
    ),
    ("CenterContainer", &["use_top_left"]),
    (
        "CharacterBody2D",
        &[
            "wall_min_slide_angle",
            "floor_block_on_wall",
            "platform_floor_layers",
            "platform_wall_layers",
        ],
    ),
    (
        "CharacterBody3D",
        &[
            "wall_min_slide_angle",
            "floor_block_on_wall",
            "platform_floor_layers",
            "platform_wall_layers",
        ],
    ),
    (
        "CodeEdit",
        &[
            "symbol_lookup_on_click",
            "symbol_tooltip_on_hover",
            "line_folding",
            "line_length_guidelines",
            "gutters_draw_breakpoints_gutter",
            "gutters_draw_bookmarks",
            "gutters_draw_executing_lines",
            "gutters_draw_fold_gutter",
            "delimiter_strings",
            "delimiter_comments",
            "code_completion_enabled",
            "code_completion_prefixes",
            "indent_use_spaces",
            "indent_automatic_prefixes",
            "auto_brace_completion_enabled",
            "auto_brace_completion_highlight_matching",
            "auto_brace_completion_pairs",
        ],
    ),
    (
        "CollisionObject2D",
        &["disable_mode", "collision_priority", "input_pickable"],
    ),
    (
        "CollisionObject3D",
        &[
            "disable_mode",
            "collision_priority",
            "input_ray_pickable",
            "input_capture_on_drag",
        ],
    ),
    ("CollisionPolygon3D", &["debug_color", "debug_fill"]),
    ("CollisionShape2D", &["debug_color"]),
    ("CollisionShape3D", &["debug_color", "debug_fill"]),
    (
        "ColorPicker",
        &[
            "edit_intensity",
            "color_mode",
            "deferred_mode",
            "picker_shape",
            "can_add_swatches",
            "sampler_visible",
            "color_modes_visible",
            "sliders_visible",
            "hex_visible",
            "presets_visible",
        ],
    ),
    ("ColorPickerButton", &["edit_intensity"]),
    ("ConeTwistJoint3D", &["bias", "relaxation"]),
    ("Container", &["accessibility_region"]),
    (
        "Control",
        &[
            "custom_maximum_size",
            "propagate_maximum_size",
            "layout_mode",
            "offset_transform_enabled",
            "offset_transform_position",
            "offset_transform_position_ratio",
            "offset_transform_scale",
            "offset_transform_rotation",
            "offset_transform_pivot",
            "offset_transform_pivot_ratio",
            "offset_transform_visual_only",
            "localize_numeral_system",
            "layout_direction",
            "translation_context",
            "tooltip_auto_translate_mode",
            "focus_behavior_recursive",
            "mouse_behavior_recursive",
            "mouse_force_pass_scroll_events",
            "shortcut_context",
            "accessibility_name",
            "accessibility_description",
            "accessibility_live",
            "accessibility_controls_nodes",
            "accessibility_described_by_nodes",
            "accessibility_labeled_by_nodes",
            "accessibility_flow_to_nodes",
        ],
    ),
    ("ConvertTransformModifier3D", &["setting_count"]),
    ("CopyTransformModifier3D", &["setting_count"]),
    (
        "DirectionalLight3D",
        &[
            "directional_shadow_mode",
            "directional_shadow_split_1",
            "directional_shadow_split_2",
            "directional_shadow_split_3",
            "directional_shadow_blend_splits",
            "directional_shadow_fade_start",
            "directional_shadow_max_distance",
            "directional_shadow_pancake_size",
            "sky_mode",
        ],
    ),
    (
        "FileDialog",
        &[
            "mode_overrides_title",
            "file_mode",
            "display_mode",
            "access",
            "root_subfolder",
            "filters",
            "filename_filter",
            "show_hidden_files",
            "use_native_dialog",
            "option_count",
            "hidden_files_toggle_enabled",
            "file_filter_toggle_enabled",
            "file_sort_options_enabled",
            "folder_creation_enabled",
            "favorites_enabled",
            "recent_list_enabled",
            "layout_toggle_enabled",
            "overwrite_warning_enabled",
            "deleting_enabled",
        ],
    ),
    ("FlowContainer", &["reverse_fill"]),
    (
        "FoldableContainer",
        &[
            "title_text_overrun_behavior",
            "foldable_group",
            "title_text_direction",
            "language",
        ],
    ),
    (
        "GPUParticles2D",
        &[
            "emitting",
            "amount_ratio",
            "sub_emitter",
            "interp_to_end",
            "preprocess",
            "randomness",
            "use_fixed_seed",
            "fixed_fps",
            "interpolate",
            "fract_delta",
            "visibility_rect",
            "draw_order",
            "trail_section_subdivisions",
            "process_material",
        ],
    ),
    (
        "GPUParticles3D",
        &[
            "emitting",
            "amount_ratio",
            "sub_emitter",
            "interp_to_end",
            "preprocess",
            "randomness",
            "use_fixed_seed",
            "fixed_fps",
            "interpolate",
            "fract_delta",
            "visibility_aabb",
            "draw_order",
            "transform_align",
            "transform_align_axis",
            "transform_align_channel_filter",
            "process_material",
            "draw_passes",
            "draw_pass_1",
            "draw_pass_2",
            "draw_pass_3",
            "draw_pass_4",
            "draw_skin",
        ],
    ),
    (
        "GPUParticlesCollisionHeightField3D",
        &["resolution", "follow_camera_enabled", "heightfield_mask"],
    ),
    ("GPUParticlesCollisionSDF3D", &["resolution", "bake_mask"]),
    (
        "GeometryInstance3D",
        &[
            "material_override",
            "material_overlay",
            "extra_cull_margin",
            "custom_aabb",
            "lod_bias",
            "ignore_occlusion_culling",
            "gi_mode",
            "gi_lightmap_texel_scale",
        ],
    ),
    (
        "GraphEdit",
        &[
            "show_grid",
            "grid_pattern",
            "snapping_enabled",
            "snapping_distance",
            "panning_scheme",
            "right_disconnects",
            "type_names",
            "connection_lines_curvature",
            "connection_lines_thickness",
            "connection_lines_antialiased",
            "zoom_step",
            "minimap_enabled",
            "minimap_size",
            "minimap_opacity",
            "show_menu",
            "show_zoom_label",
            "show_zoom_buttons",
            "show_grid_buttons",
            "show_minimap_button",
            "show_arrange_button",
        ],
    ),
    (
        "GraphElement",
        &["resizable", "draggable", "selectable", "scaling_menus"],
    ),
    (
        "GraphFrame",
        &[
            "autoshrink_enabled",
            "autoshrink_margin",
            "drag_margin",
            "tint_color_enabled",
            "tint_color",
        ],
    ),
    (
        "GraphNode",
        &["ignore_invalid_connection_type", "slots_focus_mode"],
    ),
    (
        "GridMap",
        &[
            "mesh_library",
            "physics_material",
            "cell_octant_size",
            "cell_center_x",
            "cell_center_y",
            "cell_center_z",
            "cell_scale",
            "collision_priority",
            "collision_visibility_mode",
            "bake_navigation",
        ],
    ),
    (
        "HTTPRequest",
        &[
            "download_file",
            "download_chunk_size",
            "use_threads",
            "accept_gzip",
        ],
    ),
    (
        "HingeJoint3D",
        &[
            "params/bias",
            "angular_limit/bias",
            "angular_limit/softness",
            "angular_limit/relaxation",
        ],
    ),
    ("IKModifier3D", &["mutable_bone_axes"]),
    ("ImporterMeshInstance3D", &["skeleton_path", "layer_mask"]),
    (
        "ItemList",
        &[
            "allow_reselect",
            "allow_rmb_select",
            "allow_search",
            "max_text_lines",
            "auto_width",
            "auto_height",
            "wraparound_items",
            "scroll_hint_mode",
            "tile_scroll_hint",
            "max_columns",
            "same_column_width",
            "fixed_column_width",
            "icon_mode",
            "icon_scale",
            "fixed_icon_size",
        ],
    ),
    (
        "IterateIK3D",
        &[
            "max_iterations",
            "min_distance",
            "angular_delta_limit",
            "deterministic",
            "setting_count",
        ],
    ),
    ("Joint2D", &["bias"]),
    ("Joint3D", &["solver_priority"]),
    (
        "Label",
        &[
            "label_settings",
            "autowrap_trim_flags",
            "justification_flags",
            "paragraph_separator",
            "tab_stops",
            "visible_characters_behavior",
            "text_direction",
            "language",
            "structured_text_bidi_override",
            "structured_text_bidi_override_options",
        ],
    ),
    (
        "Label3D",
        &[
            "shaded",
            "no_depth_test",
            "fixed_size",
            "alpha_hash_scale",
            "alpha_antialiasing_mode",
            "alpha_antialiasing_edge",
            "render_priority",
            "outline_render_priority",
            "outline_modulate",
            "outline_size",
            "line_spacing",
            "autowrap_trim_flags",
            "justification_flags",
            "text_direction",
            "language",
            "structured_text_bidi_override",
            "structured_text_bidi_override_options",
        ],
    ),
    (
        "Light2D",
        &[
            "blend_mode",
            "range_item_cull_mask",
            "shadow_filter",
            "shadow_filter_smooth",
            "shadow_item_cull_mask",
        ],
    ),
    (
        "Light3D",
        &[
            "light_intensity_lumens",
            "light_intensity_lux",
            "light_temperature",
            "light_color",
            "light_energy",
            "light_indirect_energy",
            "light_volumetric_fog_energy",
            "light_size",
            "light_angular_distance",
            "light_negative",
            "light_specular",
            "light_bake_mode",
            "shadow_bias",
            "shadow_normal_bias",
            "shadow_reverse_cull_face",
            "shadow_transmittance_bias",
            "shadow_opacity",
        ],
    ),
    (
        "LightOccluder2D",
        &["occluder", "sdf_collision", "occluder_light_mask"],
    ),
    (
        "LightmapGI",
        &[
            "quality",
            "supersampling",
            "supersampling_factor",
            "bounces",
            "bounce_indirect_energy",
            "directional",
            "shadowmask_mode",
            "use_texture_for_bounces",
            "use_denoiser",
            "denoiser_strength",
            "denoiser_range",
            "bias",
            "texel_scale",
            "max_texture_size",
            "environment_mode",
            "environment_custom_sky",
            "environment_custom_color",
            "environment_custom_energy",
            "camera_attributes",
            "generate_probes_subdiv",
            "light_data",
        ],
    ),
    (
        "LimitAngularVelocityModifier3D",
        &[
            "max_angular_velocity",
            "exclude",
            "chain_count",
            "joint_count",
        ],
    ),
    ("Line2D", &["antialiased"]),
    (
        "LineEdit",
        &[
            "keep_editing_on_text_submit",
            "expand_to_text_length",
            "context_menu_enabled",
            "emoji_menu_enabled",
            "backspace_deletes_composite_character_enabled",
            "clear_button_enabled",
            "shortcut_keys_enabled",
            "middle_mouse_paste_enabled",
            "deselect_on_focus_loss_enabled",
            "drag_and_drop_selection_enabled",
            "draw_control_chars",
            "virtual_keyboard_enabled",
            "virtual_keyboard_show_on_focus",
            "virtual_keyboard_type",
            "caret_blink",
            "caret_blink_interval",
            "caret_force_displayed",
            "caret_mid_grapheme",
            "text_direction",
            "language",
            "structured_text_bidi_override",
            "structured_text_bidi_override_options",
            "right_icon",
            "icon_expand_mode",
            "right_icon_scale",
        ],
    ),
    (
        "LinkButton",
        &[
            "text_direction",
            "language",
            "structured_text_bidi_override",
            "structured_text_bidi_override_options",
        ],
    ),
    (
        "LookAtModifier3D",
        &[
            "forward_axis",
            "primary_rotation_axis",
            "use_secondary_rotation",
            "origin_from",
            "origin_bone_name",
            "origin_bone",
            "origin_external_node",
            "origin_safe_margin",
            "transition_type",
            "ease_type",
            "use_angle_limitation",
            "symmetry_limitation",
            "primary_limit_angle",
            "primary_damp_threshold",
            "primary_positive_limit_angle",
            "primary_positive_damp_threshold",
            "primary_negative_limit_angle",
            "primary_negative_damp_threshold",
            "secondary_limit_angle",
            "secondary_damp_threshold",
            "secondary_positive_limit_angle",
            "secondary_positive_damp_threshold",
            "secondary_negative_limit_angle",
            "secondary_negative_damp_threshold",
        ],
    ),
    ("Marker2D", &["gizmo_extents"]),
    ("Marker3D", &["gizmo_extents"]),
    (
        "MenuBar",
        &[
            "start_index",
            "prefer_global_menu",
            "text_direction",
            "language",
        ],
    ),
    ("MultiMeshInstance2D", &["multimesh"]),
    ("MultiMeshInstance3D", &["multimesh"]),
    ("MultiplayerSpawner", &["spawn_limit"]),
    (
        "MultiplayerSynchronizer",
        &[
            "delta_interval",
            "replication_config",
            "visibility_update_mode",
            "public_visibility",
        ],
    ),
    (
        "NavigationAgent2D",
        &[
            "pathfinding_algorithm",
            "path_metadata_flags",
            "simplify_path",
            "simplify_epsilon",
            "path_return_max_length",
            "path_return_max_radius",
            "path_search_max_polygons",
            "path_search_max_distance",
            "debug_enabled",
            "debug_use_custom",
            "debug_path_custom_color",
            "debug_path_custom_point_size",
            "debug_path_custom_line_width",
        ],
    ),
    (
        "NavigationAgent3D",
        &[
            "pathfinding_algorithm",
            "path_metadata_flags",
            "simplify_path",
            "simplify_epsilon",
            "path_return_max_length",
            "path_return_max_radius",
            "path_search_max_polygons",
            "path_search_max_distance",
            "use_3d_avoidance",
            "keep_y_velocity",
            "debug_enabled",
            "debug_use_custom",
            "debug_path_custom_color",
            "debug_path_custom_point_size",
        ],
    ),
    (
        "NavigationObstacle2D",
        &["affect_navigation_mesh", "carve_navigation_mesh"],
    ),
    (
        "NavigationObstacle3D",
        &[
            "affect_navigation_mesh",
            "carve_navigation_mesh",
            "use_3d_avoidance",
        ],
    ),
    (
        "Node",
        &[
            "unique_name_in_owner",
            "process_physics_priority",
            "process_thread_group",
            "process_thread_group_order",
            "process_thread_messages",
            "physics_interpolation_mode",
            "editor_description",
        ],
    ),
    ("Node2D", &["skew"]),
    (
        "Node3D",
        &[
            "quaternion",
            "basis",
            "rotation_edit_mode",
            "rotation_order",
            "top_level",
            "visibility_parent",
        ],
    ),
    (
        "OccluderInstance3D",
        &["occluder", "bake_mask", "bake_simplification_distance"],
    ),
    ("OmniLight3D", &["omni_shadow_mode"]),
    (
        "OpenXRCompositionLayer",
        &[
            "layer_viewport",
            "use_android_surface",
            "protected_content",
            "android_surface_size",
            "sort_order",
            "alpha_blend",
            "enable_hole_punch",
            "eye_visibility",
            "swapchain_state_min_filter",
            "swapchain_state_mag_filter",
            "swapchain_state_mipmap_mode",
            "swapchain_state_horizontal_wrap",
            "swapchain_state_vertical_wrap",
            "swapchain_state_red_swizzle",
            "swapchain_state_green_swizzle",
            "swapchain_state_blue_swizzle",
            "swapchain_state_alpha_swizzle",
            "swapchain_state_max_anisotropy",
            "swapchain_state_border_color",
        ],
    ),
    (
        "OpenXRCompositionLayerCylinder",
        &["aspect_ratio", "central_angle", "fallback_segments"],
    ),
    (
        "OpenXRCompositionLayerEquirect",
        &["central_horizontal_angle", "fallback_segments"],
    ),
    ("OpenXRCompositionLayerQuad", &["quad_size"]),
    (
        "OpenXRHand",
        &[
            "motion_range",
            "hand_skeleton",
            "skeleton_rig",
            "bone_update",
        ],
    ),
    ("OpenXRRenderModel", &["render_model"]),
    (
        "OpenXRRenderModelManager",
        &["tracker", "make_local_to_pose"],
    ),
    (
        "OptionButton",
        &[
            "allow_reselect",
            "search_bar_enabled",
            "search_bar_min_item_count",
            "search_bar_fuzzy_search_enabled",
            "search_bar_fuzzy_search_max_misses",
        ],
    ),
    (
        "Parallax2D",
        &[
            "repeat_times",
            "limit_begin",
            "limit_end",
            "follow_viewport",
            "ignore_camera_scroll",
            "screen_offset",
        ],
    ),
    ("ParallaxBackground", &["scroll_ignore_camera_zoom"]),
    ("Path2D", &["curve"]),
    ("Path3D", &["curve", "debug_custom_color"]),
    ("PathFollow2D", &["progress_ratio", "cubic_interp"]),
    (
        "PathFollow3D",
        &[
            "progress_ratio",
            "rotation_mode",
            "use_model_front",
            "cubic_interp",
            "tilt_enabled",
        ],
    ),
    (
        "PhysicalBone2D",
        &[
            "bone2d_nodepath",
            "bone2d_index",
            "auto_configure_joint",
            "simulate_physics",
            "follow_bone_when_simulating",
        ],
    ),
    (
        "PhysicalBone3D",
        &[
            "joint_type",
            "joint_offset",
            "joint_rotation",
            "body_offset",
            "bounce",
            "custom_integrator",
            "linear_damp_mode",
            "angular_damp_mode",
        ],
    ),
    (
        "PinJoint3D",
        &["params/bias", "params/damping", "params/impulse_clamp"],
    ),
    (
        "Polygon2D",
        &[
            "antialiased",
            "invert_enabled",
            "invert_border",
            "internal_vertex_count",
        ],
    ),
    (
        "PopupMenu",
        &[
            "hide_on_item_selection",
            "hide_on_checkable_item_selection",
            "hide_on_state_item_selection",
            "allow_search",
            "system_menu_id",
            "prefer_native_menu",
            "shrink_height",
            "shrink_width",
            "search_bar_enabled",
            "search_bar_min_item_count",
            "search_bar_fuzzy_search_enabled",
            "search_bar_fuzzy_search_max_misses",
        ],
    ),
    (
        "ProgressBar",
        &["indeterminate", "editor_preview_indeterminate"],
    ),
    ("RayCast2D", &["hit_from_inside"]),
    (
        "RayCast3D",
        &[
            "hit_from_inside",
            "hit_back_faces",
            "debug_shape_custom_color",
            "debug_shape_thickness",
        ],
    ),
    (
        "ReflectionProbe",
        &["reflection_mask", "mesh_lod_threshold"],
    ),
    (
        "RemoteTransform2D",
        &["use_global_coordinates", "update_scale"],
    ),
    (
        "RemoteTransform3D",
        &["use_global_coordinates", "update_scale"],
    ),
    ("ResourcePreloader", &["resources"]),
    (
        "RetargetModifier3D",
        &["profile", "use_global_pose", "enable"],
    ),
    (
        "RichTextLabel",
        &[
            "scroll_active",
            "scroll_following",
            "scroll_following_visible_characters",
            "autowrap_trim_flags",
            "tab_size",
            "context_menu_enabled",
            "shortcut_keys_enabled",
            "justification_flags",
            "tab_stops",
            "custom_effects",
            "hint_underlined",
            "threaded",
            "progress_bar_delay",
            "selection_enabled",
            "deselect_on_focus_loss_enabled",
            "drag_and_drop_selection_enabled",
            "visible_characters_behavior",
            "text_direction",
            "language",
            "structured_text_bidi_override",
            "structured_text_bidi_override_options",
        ],
    ),
    (
        "RigidBody2D",
        &[
            "physics_material_override",
            "inertia",
            "custom_integrator",
            "continuous_cd",
            "max_contacts_reported",
            "linear_damp_mode",
            "angular_damp_mode",
        ],
    ),
    (
        "RigidBody3D",
        &[
            "physics_material_override",
            "inertia",
            "custom_integrator",
            "continuous_cd",
            "max_contacts_reported",
            "linear_damp_mode",
            "angular_damp_mode",
        ],
    ),
    ("RootMotionView", &["animation_path", "zero_y"]),
    ("ScrollBar", &["custom_step"]),
    (
        "ScrollContainer",
        &[
            "draw_focus_border",
            "scroll_horizontal_custom_step",
            "scroll_vertical_custom_step",
            "scroll_horizontal_by_default",
            "scroll_deadzone",
            "scroll_hint_mode",
            "tile_scroll_hint",
        ],
    ),
    ("ShapeCast2D", &["max_results", "collision_result"]),
    (
        "ShapeCast3D",
        &[
            "max_results",
            "collision_result",
            "debug_shape_custom_color",
        ],
    ),
    (
        "Skeleton3D",
        &[
            "show_rest_only",
            "modifier_callback_mode_process",
            "animate_physical_bones",
        ],
    ),
    (
        "SkeletonIK3D",
        &[
            "root_bone",
            "tip_bone",
            "override_tip_basis",
            "use_magnet",
            "magnet",
            "min_distance",
            "max_iterations",
        ],
    ),
    ("Slider", &["scrollable", "ticks_position"]),
    (
        "SliderJoint3D",
        &[
            "linear_limit/softness",
            "linear_limit/restitution",
            "linear_limit/damping",
            "linear_motion/softness",
            "linear_motion/restitution",
            "linear_motion/damping",
            "linear_ortho/softness",
            "linear_ortho/restitution",
            "linear_ortho/damping",
            "angular_limit/softness",
            "angular_limit/restitution",
            "angular_limit/damping",
            "angular_motion/softness",
            "angular_motion/restitution",
            "angular_motion/damping",
            "angular_ortho/softness",
            "angular_ortho/restitution",
            "angular_ortho/damping",
        ],
    ),
    ("SoftBody3D", &["ray_pickable", "disable_mode"]),
    (
        "SpinBox",
        &[
            "update_on_text_changed",
            "custom_arrow_step",
            "custom_arrow_round",
        ],
    ),
    ("SplineIK3D", &["setting_count"]),
    (
        "SplitContainer",
        &[
            "split_offsets",
            "touch_dragger_enabled",
            "drag_nested_intersections",
            "drag_area_margin_begin",
            "drag_area_margin_end",
            "drag_area_offset",
            "drag_area_highlight_in_editor",
        ],
    ),
    ("SpringBoneCollision3D", &["rotation_offset"]),
    (
        "SpringBoneSimulator3D",
        &["external_force", "mutable_bone_axes", "setting_count"],
    ),
    ("Sprite2D", &["frame_coords", "region_filter_clip_enabled"]),
    ("Sprite3D", &["frame_coords"]),
    (
        "SpriteBase3D",
        &[
            "shaded",
            "no_depth_test",
            "fixed_size",
            "alpha_hash_scale",
            "alpha_antialiasing_mode",
            "alpha_antialiasing_edge",
            "render_priority",
        ],
    ),
    ("StaticBody2D", &["physics_material_override"]),
    ("StaticBody3D", &["physics_material_override"]),
    ("StatusIndicator", &["tooltip", "menu"]),
    (
        "SubViewport",
        &[
            "size_2d_override",
            "size_2d_override_stretch",
            "view_count",
            "render_target_clear_mode",
            "render_target_update_mode",
        ],
    ),
    ("SubViewportContainer", &["mouse_target"]),
    (
        "TabBar",
        &[
            "clip_tabs",
            "close_with_middle_mouse",
            "tab_close_display_policy",
            "max_tab_width",
            "scrolling_enabled",
            "drag_to_rearrange_enabled",
            "switch_on_drag_hover",
            "tabs_rearrange_group",
            "scroll_to_selected",
            "select_with_rmb",
            "deselect_enabled",
        ],
    ),
    (
        "TabContainer",
        &[
            "clip_tabs",
            "switch_on_drag_hover",
            "drag_to_rearrange_enabled",
            "tabs_rearrange_group",
            "use_hidden_tabs_for_min_size",
            "tab_focus_mode",
            "deselect_enabled",
        ],
    ),
    (
        "TextEdit",
        &[
            "context_menu_enabled",
            "emoji_menu_enabled",
            "backspace_deletes_composite_character_enabled",
            "shortcut_keys_enabled",
            "deselect_on_focus_loss_enabled",
            "drag_and_drop_selection_enabled",
            "middle_mouse_paste_enabled",
            "empty_selection_clipboard_enabled",
            "indent_wrapped_lines",
            "tab_input_mode",
            "virtual_keyboard_enabled",
            "virtual_keyboard_show_on_focus",
            "scroll_smooth",
            "scroll_v_scroll_speed",
            "scroll_past_end_of_file",
            "scroll_fit_content_height",
            "scroll_fit_content_width",
            "minimap_draw",
            "minimap_width",
            "caret_type",
            "caret_blink",
            "caret_blink_interval",
            "caret_draw_when_editable_disabled",
            "caret_move_on_right_click",
            "caret_mid_grapheme",
            "caret_multiple",
            "use_default_word_separators",
            "use_custom_word_separators",
            "custom_word_separators",
            "syntax_highlighter",
            "highlight_all_occurrences",
            "highlight_current_line",
            "draw_control_chars",
            "draw_tabs",
            "draw_spaces",
            "text_direction",
            "language",
            "structured_text_bidi_override",
            "structured_text_bidi_override_options",
        ],
    ),
    ("TextureButton", &["ignore_texture_size"]),
    (
        "TextureProgressBar",
        &[
            "stretch_margin_left",
            "stretch_margin_top",
            "stretch_margin_right",
            "stretch_margin_bottom",
        ],
    ),
    ("TextureRect", &["expand_mode"]),
    (
        "TileMap",
        &[
            "tile_set",
            "rendering_quadrant_size",
            "collision_animatable",
            "collision_visibility_mode",
            "navigation_visibility_mode",
        ],
    ),
    (
        "TileMapLayer",
        &[
            "tile_map_data",
            "tile_set",
            "occlusion_enabled",
            "x_draw_order_reversed",
            "rendering_quadrant_size",
            "collision_enabled",
            "use_kinematic_bodies",
            "collision_visibility_mode",
            "physics_quadrant_size",
            "navigation_enabled",
            "navigation_visibility_mode",
        ],
    ),
    ("Timer", &["process_callback", "ignore_time_scale"]),
    (
        "TouchScreenButton",
        &["bitmask", "shape_centered", "shape_visible"],
    ),
    (
        "Tree",
        &[
            "column_titles_visible",
            "allow_reselect",
            "allow_rmb_select",
            "allow_search",
            "hide_folding",
            "enable_recursive_folding",
            "enable_drag_unfolding",
            "hide_root",
            "drop_mode_flags",
            "auto_tooltip",
            "scroll_horizontal_enabled",
            "scroll_vertical_enabled",
            "scroll_hint_mode",
            "tile_scroll_hint",
        ],
    ),
    ("TwoBoneIK3D", &["setting_count"]),
    (
        "VideoStreamPlayer",
        &["audio_track", "volume_db", "buffering_msec"],
    ),
    (
        "Viewport",
        &[
            "disable_3d",
            "use_xr",
            "own_world_3d",
            "world_3d",
            "handle_input_locally",
            "snap_2d_transforms_to_pixel",
            "snap_2d_vertices_to_pixel",
            "msaa_2d",
            "msaa_3d",
            "screen_space_aa",
            "use_taa",
            "use_debanding",
            "use_occlusion_culling",
            "mesh_lod_threshold",
            "debug_draw",
            "use_hdr_2d",
            "scaling_3d_mode",
            "scaling_3d_scale",
            "anisotropic_filtering_level",
            "fsr_sharpness",
            "vrs_mode",
            "vrs_update_mode",
            "vrs_texture",
            "canvas_item_default_texture_filter",
            "canvas_item_default_texture_repeat",
            "audio_listener_enable_2d",
            "audio_listener_enable_3d",
            "physics_object_picking",
            "physics_object_picking_sort",
            "physics_object_picking_first_only",
            "gui_disable_input",
            "gui_snap_controls_to_pixels",
            "gui_embed_subwindows",
            "gui_drag_threshold",
            "sdf_oversize",
            "sdf_scale",
            "positional_shadow_atlas_size",
            "positional_shadow_atlas_16_bits",
            "positional_shadow_atlas_quad_0",
            "positional_shadow_atlas_quad_1",
            "positional_shadow_atlas_quad_2",
            "positional_shadow_atlas_quad_3",
            "canvas_cull_mask",
            "oversampling",
            "oversampling_override",
        ],
    ),
    ("VisibleOnScreenNotifier2D", &["show_rect"]),
    ("VoxelGI", &["subdiv", "camera_attributes"]),
    (
        "Window",
        &[
            "initial_position",
            "current_screen",
            "nonclient_area",
            "mouse_passthrough_polygon",
            "wrap_controls",
            "transient",
            "transient_to_focused",
            "exclusive",
            "unresizable",
            "borderless",
            "always_on_top",
            "unfocusable",
            "popup_window",
            "extend_to_title",
            "mouse_passthrough",
            "sharp_corners",
            "exclude_from_capture",
            "popup_wm_hint",
            "minimize_disabled",
            "maximize_disabled",
            "force_native",
            "min_size",
            "max_size",
            "keep_title_visible",
            "content_scale_size",
            "content_scale_mode",
            "content_scale_aspect",
            "content_scale_stretch",
            "content_scale_factor",
            "hdr_output_requested",
            "accessibility_name",
            "accessibility_description",
        ],
    ),
    (
        "WorldEnvironment",
        &["environment", "camera_attributes", "compositor"],
    ),
    (
        "XRBodyModifier3D",
        &["body_tracker", "body_update", "bone_update"],
    ),
    ("XRFaceModifier3D", &["face_tracker"]),
    ("XRHandModifier3D", &["hand_tracker", "bone_update"]),
    ("XRNode3D", &["tracker", "pose", "show_when_tracked"]),
    ("XROrigin3D", &["world_scale"]),
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    /// Crates that read, write or list properties without making them do anything.
    const SILENT: &[&str] = &["classes", "editor", "export", "import", "studio"];

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// The texts between quotes in what is not a comment or a test.
    fn literals() -> BTreeSet<String> {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut files = Vec::new();
        for entry in std::fs::read_dir(crates).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.join("src").is_dir() && !SILENT.contains(&name.as_str()) {
                sources(&path.join("src"), &mut files);
            }
        }
        let mut out = BTreeSet::new();
        for file in files {
            if file.to_string_lossy().contains("tests") {
                continue;
            }
            let text = std::fs::read_to_string(&file).unwrap().replace('\r', "");
            let text = text.split("#[cfg(test)]\nmod ").next().unwrap();
            for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
                out.extend(line.split('"').skip(1).step_by(2).map(str::to_owned));
            }
        }
        out
    }

    /// Whether `name` is what `pattern`, a text with `{…}` in it, may be once written.
    fn may_be(pattern: &str, name: &str) -> bool {
        let Some((before, rest)) = pattern.split_once('{') else {
            return false;
        };
        let Some((_, after)) = rest.split_once('}') else {
            return false;
        };
        let plain = |s: &str| s.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        plain(before)
            && plain(after)
            && before.len() + after.len() >= 4
            && name.len() > before.len() + after.len()
            && name.starts_with(before)
            && name.ends_with(after)
    }

    #[test]
    fn what_does_nothing_is_what_nobody_reads() {
        let read = literals();
        let patterns: Vec<&String> = read.iter().filter(|l| l.contains('{')).collect();
        let mut found = Vec::new();
        for class in crate::all() {
            // Each axis of this joint is read by names put together from four parts.
            if class.name == "Generic6DOFJoint3D" {
                continue;
            }
            let names: Vec<&str> = class
                .props
                .iter()
                .map(|p| p.name)
                .filter(|n| !read.contains(*n) && !patterns.iter().any(|p| may_be(p, n)))
                .collect();
            if !names.is_empty() {
                found.push((class.name, names));
            }
        }
        if std::env::var_os("ORBE_BLESS").is_some() {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/idle.rs");
            let text = std::fs::read_to_string(&path).unwrap();
            let start = "&[(&str, &[&str])] = &[\n";
            let (head, rest) = text.split_once(start).unwrap();
            let (_, tail) = rest.split_once("\n];\n").unwrap_or(("", rest));
            let rows: Vec<String> = found
                .iter()
                .map(|(c, names)| format!("    ({c:?}, &{names:?}),"))
                .collect();
            let tail = tail.trim_start_matches("];\n");
            let new = format!("{head}{start}{}\n];\n{tail}", rows.join("\n"));
            std::fs::write(&path, new).unwrap();
            return;
        }
        let kept: Vec<(&str, Vec<&str>)> =
            super::IDLE.iter().map(|(c, n)| (*c, n.to_vec())).collect();
        for (class, names) in &found {
            let old = kept.iter().find(|(c, _)| c == class);
            let old = old.map_or(&[][..], |(_, n)| n.as_slice());
            assert_eq!(names, old, "{class}: run with ORBE_BLESS=1");
        }
        assert_eq!(found, kept, "run with ORBE_BLESS=1");
    }
}
