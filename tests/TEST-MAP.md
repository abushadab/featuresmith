# Where the Python tests went

The Python version had 225 test functions (several with sub-cases). Each is listed once: 217 carried over, 1 changed with the behaviour it tested, 7 dropped with a reason.

"golden `x`" is the sequence `tests/golden/scenarios/x.json`, recorded from the Python version and compared byte for byte by `tests/golden.rs`. `file::name` is a test in `tests/file.rs`.


## test_agent_context.py

| Python test | Now |
| --- | --- |
| `cache_inside_the_safety_margin_counts_as_expired` | `agents::a_warm_cache_resumes_until_the_safety_margin` |
| `check_subagent_context_returns_only_recommendation` | golden `spec` |
| `compaction_returns_spawn_new` | `agents::a_full_or_compacted_context_is_not_resumed` |
| `context_threshold_is_inclusive` | `agents::a_full_or_compacted_context_is_not_resumed` |
| `five_minute_cache_uses_its_own_ttl` | `agents::a_warm_cache_resumes_until_the_safety_margin` |
| `missing_transcript_or_usage_fails_clearly` | `agents::missing_transcripts_and_strange_ids_are_errors` |
| `path_like_agent_ids_are_rejected` | `agents::missing_transcripts_and_strange_ids_are_errors` |
| `read_only_request_keeps_the_last_written_ttl` | `agents::a_warm_cache_resumes_until_the_safety_margin` |
| `unconfigured_window_measures_a_subagent_against_200k` | `agents::the_window_is_200k_unless_configured_or_shown_to_be_larger` |
| `unknown_ttl_assumes_five_minutes` | `agents::a_warm_cache_resumes_until_the_safety_margin` |
| `uuid_style_agent_ids_are_valid_claude_ids` | `agents::missing_transcripts_and_strange_ids_are_errors` |
| `warm_one_hour_cache_resumes_with_minutes_left` | `agents::a_warm_cache_resumes_until_the_safety_margin` |
| `window_defaults_to_200k_and_follows_the_model_and_observed_usage` | `agents::the_window_is_200k_unless_configured_or_shown_to_be_larger` |

## test_agent_registry.py

| Python test | Now |
| --- | --- |
| `compacted_or_threshold_exceeded_slot_returns_minimal_spawn_result` | golden `spec` |
| `expired_cache_says_why_it_spawns_new` | `agents::without_a_nickname_the_newest_reusable_one_wins_and_the_rest_are_superseded` |
| `hyphenated_and_underscored_roles_are_the_same_slot` | `agents::a_registered_agent_is_reused_and_a_new_one_supersedes_it` |
| `minimal_native_payloads_through_mcp_preserve_internal_selection` | golden `spec` |
| `missing_slot_recommends_new_agent` | `agents::a_registered_agent_is_reused_and_a_new_one_supersedes_it` |
| `new_registration_atomically_supersedes_current_owner` | `agents::a_registered_agent_is_reused_and_a_new_one_supersedes_it` |
| `nickname_disambiguates_parallel_agents_with_the_same_role` | `agents::without_a_nickname_the_newest_reusable_one_wins_and_the_rest_are_superseded` |
| `nickname_free_check_selects_newest_reusable_parallel_agent` | `agents::without_a_nickname_the_newest_reusable_one_wins_and_the_rest_are_superseded` |
| `nickname_free_check_supersedes_a_single_over_30_percent_agent` | `agents::without_a_nickname_the_newest_reusable_one_wins_and_the_rest_are_superseded` |
| `nickname_free_check_supersedes_dead_and_full_agents` | `agents::without_a_nickname_the_newest_reusable_one_wins_and_the_rest_are_superseded` |
| `public_slot_omits_absent_nickname_without_changing_internal_owner` | golden `spec` |
| `register_and_check_reusable_slot` | `agents::a_registered_agent_is_reused_and_a_new_one_supersedes_it` |
| `registered_agent_without_session_safely_recommends_spawn` | `agents::an_agent_without_a_usable_transcript_means_spawn` |
| `registered_timestamps_are_iso_with_a_local_offset` | golden `spec`, `hook` (registry dump) |
| `registration_metadata_is_available_by_agent_id` | golden `spec`, `hook` (registry dump) |
| `registration_validates_slot_and_agent_fields` | `agents::slot_fields_are_validated` |
| `reregistering_same_agent_and_nickname_is_idempotent` | `agents::a_registered_agent_is_reused_and_a_new_one_supersedes_it` |
| `unknown_nickname_recommends_new_agent` | `agents::without_a_nickname_the_newest_reusable_one_wins_and_the_rest_are_superseded` |
| `warm_cache_resumes_with_minutes_left` | `agents::without_a_nickname_the_newest_reusable_one_wins_and_the_rest_are_superseded` |

## test_claude_turn.py

| Python test | Now |
| --- | --- |
| `command_shape` | dropped: the turn runner these test is not used by any command or tool; the commands sessions run are in `sessions::a_session_is_its_own_detached_process_with_the_expected_arguments` |
| `compact_schema_drops_the_dialect_uri` | dropped: the turn runner these test is not used by any command or tool; the commands sessions run are in `sessions::a_session_is_its_own_detached_process_with_the_expected_arguments` |
| `errors_are_failures` | `settings::the_last_result_of_a_turn_decides_it` |
| `later_error_result_overrides_an_earlier_success` | `settings::the_last_result_of_a_turn_decides_it` |
| `slug_replaces_every_non_alphanumeric` | dropped: the turn runner these test is not used by any command or tool; the commands sessions run are in `sessions::a_session_is_its_own_detached_process_with_the_expected_arguments` |
| `stop_terminates_the_process_group` | dropped: the turn runner these test is not used by any command or tool; the commands sessions run are in `sessions::a_session_is_its_own_detached_process_with_the_expected_arguments` |
| `structured_output_becomes_the_final_message` | `settings::the_last_result_of_a_turn_decides_it` |
| `success_writes_stream_stderr_and_final_files` | golden `lead` (session log files) |

## test_cli.py

| Python test | Now |
| --- | --- |
| `doctor_flags_missing_config_and_stale_render` | golden `cli` |
| `doctor_reports_problems_and_succeeds_on_a_good_project` | golden `cli` |
| `hook_subcommand_reads_stdin_and_exits_2_on_failure` | golden `hook` |
| `importing_the_server_has_no_side_effects` | dropped: Python imports; a compiled program has none |
| `parser_accepts_the_documented_commands` | golden `cli` |
| `render_and_check_exit_codes` | golden `cli` |
| `render_errors_exit_2` | golden `cli` |
| `serve_fails_clearly_without_a_config` | golden `cli` |
| `serve_speaks_mcp_over_stdio_for_each_agent` | golden `spec`, `lead`, `build` |

## test_config.py

| Python test | Now |
| --- | --- |
| `claude_executable_defaults_to_claude_and_is_configurable` | `settings::defaults_follow_the_design` |
| `default_projects_root_is_the_claude_directory` | `settings::defaults_follow_the_design` |
| `defaults_follow_the_design` | `settings::defaults_follow_the_design` |
| `git_identity_needs_both_values` | `settings::documents_resolve_against_the_repository_and_flags_follow_what_exists` |
| `gitignore_text_matches_the_design` | `settings::the_gitignore_keeps_specs_and_plans` |
| `invalid_values_are_rejected` | `settings::invalid_values_are_rejected` |
| `missing_file_points_at_init` | `settings::documents_resolve_against_the_repository_and_flags_follow_what_exists` |
| `paths_resolve_against_repo_root_and_flags_follow_existence` | `settings::documents_resolve_against_the_repository_and_flags_follow_what_exists` |
| `project_name_is_required` | `settings::invalid_values_are_rejected` |
| `settings_come_from_the_config` | `settings::defaults_follow_the_design` |
| `unknown_keys_are_reported_not_fatal` | `settings::defaults_follow_the_design` |

## test_fenced_status.py

| Python test | Now |
| --- | --- |
| `fenced_turn_status_and_decision_parse_cleanly` | `settings::a_fenced_turn_status_and_decision_are_read` |

## test_formats.py

| Python test | Now |
| --- | --- |
| `assignment_files_embed_absolute_paths` | `settings::servers_name_the_project_and_return_paths_inside_it_with_local_times` |
| `chat_header_names_the_project_not_a_product` | golden `spec`, `lead`, `build` (file dumps) |
| `chat_headers_use_local_iso_timestamps_and_are_parseable` | `settings::servers_name_the_project_and_return_paths_inside_it_with_local_times` |
| `every_returned_path_is_absolute_and_inside_the_project` | `settings::servers_name_the_project_and_return_paths_inside_it_with_local_times` |
| `handoff_chat_is_a_featuresmith_thread` | golden `spec`, `lead`, `build` (file dumps) |
| `no_project_specific_token_pattern_remains` | `render::the_shipped_templates_name_only_tools_that_exist_and_no_outside_words` (the pattern list in `src/secrets.rs` was ported one to one) |
| `parallel_processes_do_not_lose_chat_messages` | `sessions::processes_appending_to_one_chat_lose_nothing` |
| `secret_patterns_are_generic` | `settings::raw_secrets_are_recognised_and_stand_ins_are_not` |

## test_hook.py

| Python test | Now |
| --- | --- |
| `assignment_path_alone_identifies_the_slot_with_absolute_or_relative_paths` | golden `hook` + `handoff::the_hook_reads_relative_assignment_paths_and_ignores_others_without_a_database` |
| `failures_exit_2_with_a_message_for_the_agent` | golden `hook` |
| `manifest_roles_extend_the_defaults` | golden `hook` |
| `other_subagents_and_tools_are_ignored` | golden `hook` + `handoff::the_hook_reads_relative_assignment_paths_and_ignores_others_without_a_database` |
| `registers_a_build_role_from_the_launch_prompt` | golden `hook` |
| `registrations_share_one_database` | golden `hook` |
| `spec_role_slugs_are_normalized_consistently` | golden `hook` |

## test_modes.py

| Python test | Now |
| --- | --- |
| `deep_mode_matches_the_proven_setup` | `render::modes_choose_models_and_efforts_and_overrides_win` |
| `saver_mode_has_no_opus_high_and_overrides_win` | `render::modes_choose_models_and_efforts_and_overrides_win` |

## test_render.py

| Python test | Now |
| --- | --- |
| `a_shared_part_in_a_dead_branch_still_counts_as_included` | `render::optional_pieces_and_extra_directories_follow_the_config` |
| `additional_directories_include_a_separate_repo_root` | `render::optional_pieces_and_extra_directories_follow_the_config` |
| `all_flags_off` | `render::the_shipped_templates_render_cleanly_with_everything_on_and_off` + golden `render-*` |
| `all_flags_on` | `render::the_shipped_templates_render_cleanly_with_everything_on_and_off` + golden `render-*` |
| `blank_line_runs_collapse_outside_code_fences` | `render::conditional_blocks` |
| `check_mode_reports_stale_files_and_does_not_write` | `render::check_reports_without_writing_and_stale_outputs_are_removed` |
| `config_and_path_placeholders` | `render::values_and_paths_are_filled_in_and_unknown_ones_are_errors` |
| `duplicate_unknown_and_misnumbered_parts_are_errors` | `render::template_mistakes_are_reported` |
| `errors` | `render::conditional_blocks` |
| `every_tool_the_templates_name_exists` | `render::the_shipped_templates_name_only_tools_that_exist_and_no_outside_words` |
| `fixture_style_notes_are_not_rendered` | `render::prompts_subagents_guidance_settings_and_mcp_are_rendered` |
| `flags_off_drop_the_optional_pieces` | `render::optional_pieces_and_extra_directories_follow_the_config` |
| `frontmatter_name_must_match_the_manifest_role` | `render::template_mistakes_are_reported` |
| `gitignore_keeps_specs_and_plans_and_ignores_the_rest` | `render::the_gitignore_keeps_specs_and_plans_in_git` |
| `inline_and_nested_blocks` | `render::conditional_blocks` |
| `malformed_placeholders_do_not_slip_through` | `render::values_and_paths_are_filled_in_and_unknown_ones_are_errors` |
| `manifest_problems_are_reported` | `render::template_mistakes_are_reported` |
| `missing_config_is_a_render_error` | `render::other_roles_serena_and_a_missing_config` |
| `negated_flags` | `render::conditional_blocks` |
| `nested_multiline_blocks` | `render::conditional_blocks` |
| `no_forbidden_words_ship_in_the_templates` | `render::the_shipped_templates_name_only_tools_that_exist_and_no_outside_words` |
| `plugin_root_must_hold_templates_and_server` | dropped: there is no plugin root any more |
| `renders_prompts_subagents_guidance_settings_and_mcp` | `render::prompts_subagents_guidance_settings_and_mcp_are_rendered` |
| `required_shared_parts_are_enforced` | `render::template_mistakes_are_reported` |
| `roles_unknown_to_the_hook_are_written_for_it` | `render::other_roles_serena_and_a_missing_config` |
| `second_render_is_a_no_op_and_stale_outputs_are_removed` | `render::check_reports_without_writing_and_stale_outputs_are_removed` |
| `serena_without_a_url_is_an_error` | `render::other_roles_serena_and_a_missing_config` |
| `standalone_tag_lines_vanish_without_blank_lines` | `render::conditional_blocks` |
| `templates_override_and_agent_filter` | `render::other_roles_serena_and_a_missing_config` |
| `unknown_or_unset_values_are_errors` | `render::values_and_paths_are_filled_in_and_unknown_ones_are_errors` |

## test_sessions.py

| Python test | Now |
| --- | --- |
| `a_fresh_store_object_sees_a_session_started_by_another` | `sessions::a_session_is_its_own_detached_process_with_the_expected_arguments` |
| `artifacts_none_and_bullets` | `settings::turn_status_and_decision_blocks_are_parsed` |
| `decision_block` | `settings::turn_status_and_decision_blocks_are_parsed` |
| `decision_block_before_turn_status_is_still_found` | `settings::turn_status_and_decision_blocks_are_parsed` |
| `failed_turns_and_missing_results_are_failed` | golden `lead` |
| `last_block_wins_and_missing_or_invalid_status` | `settings::turn_status_and_decision_blocks_are_parsed` |
| `last_result_event_is_final` | golden `lead` |
| `missing_agent_root_is_a_clear_error` | `sessions::an_agent_folder_that_is_missing_names_render` |
| `pause_refuses_idle_sessions_and_never_signals_a_recycled_pid` | golden `lead` + `sessions::a_recycled_pid_is_never_signalled` |
| `pause_signals_only_the_recorded_pid_and_resume_is_allowed_after` | golden `lead` + `sessions::a_recycled_pid_is_never_signalled` |
| `resume_uses_the_same_session_and_refuses_while_running` | golden `lead` + `sessions::a_session_is_its_own_detached_process_with_the_expected_arguments` |
| `running_sessions_report_a_note_instead_of_a_result` | golden `lead` |
| `set_priority_and_validation` | golden `lead` |
| `start_runs_claude_detached_with_the_documented_flags` | `sessions::a_session_is_its_own_detached_process_with_the_expected_arguments` |
| `the_process_has_its_own_session_so_it_outlives_the_server` | `sessions::a_session_is_its_own_detached_process_with_the_expected_arguments` |
| `tool_schemas` | golden `lead` |
| `tools_round_trip` | golden `lead` |
| `turn_status_block` | `settings::turn_status_and_decision_blocks_are_parsed` |

## test_spec_tool_schemas.py

| Python test | Now |
| --- | --- |
| `advisor_assignment_exposes_neutral_decision_contract` | golden `spec` (`tools/list`, compared whole) |
| `assignment_log_tools_are_provenance_only` | golden `spec` (`tools/list`, compared whole) |
| `every_exposed_field_has_a_description` | golden `spec` (`tools/list`, compared whole) |
| `fixed_modes_lenses_and_handoff_status_expose_fixed_values` | golden `spec` (`tools/list`, compared whole) |
| `flexible_fields_are_described_without_false_enums` | golden `spec` (`tools/list`, compared whole) |
| `ids_and_ranges_expose_existing_validation_constraints` | golden `spec` (`tools/list`, compared whole) |
| `research_questions_expose_bounded_assignment_contract` | golden `spec` (`tools/list`, compared whole) |
| `round_constraints_match_transport_behavior` | golden `spec` (`tools/list`, compared whole) |
| `subagent_slot_schema_exposes_stable_identity` | golden `spec` (`tools/list`, compared whole) |

## test_start_resolver.py

| Python test | Now |
| --- | --- |
| `a_failed_render_keeps_the_old_version_while_it_exists` | `start::a_failed_render_keeps_the_old_files_while_their_program_exists` |
| `a_gone_version_with_no_install_stops_and_names_the_update_command` | changed: with one program, the running one is the install; a recorded program that is gone is rendered again (`start::files_from_an_older_version_are_rendered_again_before_the_start`) |
| `a_local_checkout_with_a_new_version_is_rendered_again` | `start::files_from_an_older_version_are_rendered_again_before_the_start` |
| `a_running_session_stops_the_render_but_not_the_start` | `start::nothing_is_rendered_while_a_session_runs` |
| `an_unchanged_local_checkout_starts_without_asking_claude` | `start::files_from_an_older_version_are_rendered_again_before_the_start` |
| `an_updated_install_is_rendered_and_state_and_config_are_left_alone` | `start::files_from_an_older_version_are_rendered_again_before_the_start` |
| `the_install_for_this_project_wins_and_a_local_folder_is_followed` | dropped: chose among plugin installs, which no longer exist |

## test_start_script.py

| Python test | Now |
| --- | --- |
| `start_runs_claude_in_the_lead_agent_folder` | `start::the_first_run_sets_up_and_starts_claude_in_the_lead_folder` |

## test_tools_path.py

| Python test | Now |
| --- | --- |
| `finds_tool_in_fallback_dir_when_path_is_minimal` | `settings::claude_is_found_in_the_usual_folder_when_path_lacks_it` |
| `keeps_explicit_paths_and_unknown_names` | `settings::claude_is_found_in_the_usual_folder_when_path_lacks_it` |

## test_transports.py

| Python test | Now |
| --- | --- |
| `build_handoff_accepts_canonical_paths_and_normalizes_status` | golden `build` + `handoff::a_handoff_takes_only_the_canonical_summary_and_a_completed_status` |
| `build_handoff_rejects_missing_implementation_summary` | golden `build` |
| `build_handoff_rejects_noncanonical_absolute_paths_and_statuses` | golden `build` + `handoff::a_handoff_takes_only_the_canonical_summary_and_a_completed_status` |
| `build_handoff_rejects_old_or_malformed_summary` | golden `build` |
| `build_handoff_rejects_open_claim_verdict` | golden `build` |
| `build_handoff_rejects_summary_outside_named_workitem` | golden `build` |
| `build_handoff_rejects_summary_symlink` | golden `build` |
| `count_and_read_chat_ranges` | golden `build` |
| `create_implementation_engineer_assignment_writes_file_and_chat_pointer` | golden `build` |
| `create_investigator_assignment_writes_file_and_chat_pointer` | golden `build` |
| `create_planner_assignment_rejects_invalid_mode_before_writing` | golden `build` |
| `create_planner_assignment_writes_file_and_chat_pointer` | golden `build` |
| `create_read_and_append_chat` | golden `build` |
| `cross_agent_handoff_chat_and_build_completion_handoff` | golden `build`, `lead` |
| `lead_has_no_subagent_assignment_tools` | golden `spec`, `lead`, `build` (`tools/list`) |
| `lead_intent_and_handoff_follow_the_chat_shape` | golden `lead` |
| `legacy_specflow_lazily_creates_assignment_log` | golden `spec` + `handoff::a_specflow_without_an_advice_folder_gets_one` |
| `minimal_chat_read_through_mcp_preserves_stored_messages` | golden `build` |
| `planner_assignment_accepts_uppercase_plan_file_name` | golden `build` |
| `planner_assignment_mode_is_a_required_mcp_enum` | golden `build` |
| `planner_assignment_rejects_missing_or_unsafe_output_with_correction_guide` | golden `build` |
| `planner_assignment_rejects_output_symlink_without_writing` | golden `build` |
| `planner_pointer_validates_the_linked_assignment_before_appending` | golden `build` |
| `rejects_duplicate_and_invalid_workitem_id` | golden `build` |
| `rejects_raw_secrets` | golden `build` |
| `server_instructions_name_the_project_not_a_product` | `settings::servers_name_the_project_and_return_paths_inside_it_with_local_times` |
| `servers_register_their_toolset_over_mcp` | golden `spec`, `lead`, `build` (`tools/list`) |
| `spec_assignment_tools_follow_spec_handoff_shape` | golden `spec` + `handoff::a_specflow_without_an_advice_folder_gets_one` |
| `spec_cannot_post_to_the_handoff_chat_directly` | golden `spec`, `lead`, `build` (`tools/list`) |
| `spec_mcp_tools_use_specflow_id_parameter` | golden `spec` + `handoff::a_specflow_without_an_advice_folder_gets_one` |
| `spec_revision_reuses_legacy_output_path` | golden `spec` + `handoff::a_specflow_without_an_advice_folder_gets_one` |
| `state_layout_is_derived_from_the_project_directory` | golden `build` |
| `toolsets_hold_exactly_the_agents_tools` | golden `spec`, `lead`, `build` (`tools/list`) |
| `workitem_file_symlink_is_rejected` | golden `build` |

## test_trust.py

| Python test | Now |
| --- | --- |
| `a_clobbered_write_is_retried_once` | `src/trust.rs` `tests::a_clobbered_write_is_retried_once` |
| `a_symlinked_file_stays_a_symlink` | `trust::a_missing_file_is_created_and_a_symlink_stays_a_link` |
| `a_trust_failure_stops_the_launch_with_a_clear_error` | golden `trust`, `cli` |
| `auto_trust_off_writes_nothing_and_refuses_an_untrusted_folder` | `trust::with_auto_trust_off_nothing_is_written_and_an_untrusted_folder_is_refused` (every test runs with its own HOME and config folder) |
| `doctor_reports_the_trust_state` | golden `cli` + `trust::a_file_that_cannot_be_read_as_expected_is_never_overwritten` |
| `existing_project_entries_keep_their_other_keys` | `trust::only_the_trust_key_changes_and_the_original_is_backed_up_once` |
| `failure_is_reported_on_stderr_with_exit_1` | `trust::a_file_that_cannot_be_read_as_expected_is_never_overwritten` |
| `gives_up_with_a_clear_error_after_one_retry` | `src/trust.rs` `tests::it_gives_up_after_one_retry` |
| `idempotent_second_run_writes_nothing` | `trust::only_the_trust_key_changes_and_the_original_is_backed_up_once` |
| `invalid_json_is_never_overwritten` | `trust::a_file_that_cannot_be_read_as_expected_is_never_overwritten` |
| `missing_config_exits_2` | golden `trust`, `cli` |
| `missing_file_is_created_without_a_backup` | `trust::a_missing_file_is_created_and_a_symlink_stays_a_link` |
| `one_time_backup_of_the_original` | `trust::only_the_trust_key_changes_and_the_original_is_backed_up_once` |
| `permissions_are_kept_and_no_temp_files_remain` | `trust::only_the_trust_key_changes_and_the_original_is_backed_up_once` |
| `roots_are_git_roots_and_repo_root_is_added_when_different` | golden `trust` + `trust::git_roots_and_the_main_checkout_of_a_worktree_are_trusted` |
| `sets_only_the_trust_key_and_keeps_everything_else` | `trust::only_the_trust_key_changes_and_the_original_is_backed_up_once` |
| `start_and_resume_trust_the_project_before_launching` | golden `trust`, `cli` |
| `the_file_lives_in_the_config_dir_or_home` | `trust::without_a_config_folder_the_file_is_in_home` |
| `the_test_suite_never_touches_the_real_claude_json` | `trust::with_auto_trust_off_nothing_is_written_and_an_untrusted_folder_is_refused` (every test runs with its own HOME and config folder) |
| `the_tool_returns_the_error` | golden `trust`, `cli` |
| `trust_state_is_read_only` | `trust::with_auto_trust_off_nothing_is_written_and_an_untrusted_folder_is_refused` (every test runs with its own HOME and config folder) |
| `trusts_the_project_root_and_a_different_repo_root` | golden `trust` + `trust::git_roots_and_the_main_checkout_of_a_worktree_are_trusted` |
| `unwritable_location_is_a_trust_error` | `trust::an_unwritable_folder_is_an_error` |

## test_trust_worktree.py

| Python test | Now |
| --- | --- |
| `linked_worktree_also_trusts_main_checkout` | `trust::git_roots_and_the_main_checkout_of_a_worktree_are_trusted` |
| `normal_checkout_trusts_only_itself` | `trust::git_roots_and_the_main_checkout_of_a_worktree_are_trusted` |

## test_usage.py

| Python test | Now |
| --- | --- |
| `before_the_reset_it_keeps_waiting_and_sleeps_no_longer_than_needed` | `wait::equal_priorities_pause_the_most_recent_and_it_waits_for_the_reset` + `wait::it_wakes_for_the_reset_however_long_the_interval_is` |
| `below_the_threshold_it_keeps_polling` | `wait::the_lowest_priority_session_is_paused_and_its_reset_reported` |
| `doctor_reports_whether_usage_can_read_a_token` | golden `cli` |
| `fetch_errors_are_retried` | `wait::the_lowest_priority_session_is_paused_and_its_reset_reported` |
| `it_pauses_only_by_the_recorded_pid` | `sessions::a_recycled_pid_is_never_signalled` (the watcher pauses through the same call) |
| `nothing_to_watch_exits_idle` | `wait::nothing_to_watch_and_no_login_end_at_once` |
| `pauses_the_lowest_priority_running_session_at_the_threshold` | `wait::the_lowest_priority_session_is_paused_and_its_reset_reported` |
| `priority_ties_pause_the_most_recently_started` | `wait::equal_priorities_pause_the_most_recent_and_it_waits_for_the_reset` |
| `request_shape_and_parsing` | `wait::usage_sends_the_token_once_and_prints_the_windows` |
| `reset_is_reported_once_the_reset_time_has_passed` | `wait::the_lowest_priority_session_is_paused_and_its_reset_reported` |
| `sessions_paused_by_hand_do_not_trigger_reset` | `wait::nothing_to_watch_and_no_login_end_at_once` |
| `token_is_read_from_the_claude_config_dir` | `wait::usage_sends_the_token_once_and_prints_the_windows` |
| `unavailable_usage_exits_cleanly` | `wait::nothing_to_watch_and_no_login_end_at_once` |
| `unusable_payloads_are_errors` | `wait::unusable_answers_and_rejected_tokens_are_reported` |
| `usage_command_output_and_exit_codes` | `wait::unusable_answers_and_rejected_tokens_are_reported` |
| `wait_command_through_the_cli` | golden `lead` |
| `wait_returns_when_a_named_session_ends_and_prints_its_status` | golden `lead` |
| `wait_times_out_and_unknown_ids_fail` | golden `lead` |
| `wait_with_no_ids_waits_for_any_running_session` | `wait::without_names_the_first_session_to_finish_is_reported` |
| `wait_without_a_status_block_says_so` | `wait::without_names_the_first_session_to_finish_is_reported` |
| `watch_usage_command_end_to_end_against_the_mock_endpoint` | `wait::the_lowest_priority_session_is_paused_and_its_reset_reported` |
