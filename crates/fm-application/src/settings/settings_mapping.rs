//! `Settings` (`fm-settings`) <-> `SettingsDto` (`fm-transport-dto`) conversion.
//!
//! Split out of the `FileManagerService` facade (task 0119) — a self-contained pair of pure
//! conversion functions with no dependency on the rest of the facade.

use crate::settings::sync_profile_mapping::{sync_profile_from_dto, sync_profile_to_dto};
use fm_settings::{
    CompareCase, ConflictPolicy, CustomTerminalColours, CustomTheme, DateFormat, DefaultPaneLayout,
    DirectoryTreeSettings, DocumentHubSettings, FilterCriteria, FilterKind, FilterPreset,
    FilterToggle, ImagePreset, Language, LightboxSettings, MapBasemap, MapGeocoder, MapSettings,
    MultiRenameCaseTransform, MultiRenamePreset, MultiRenameRules, MultiRenameSequence,
    NameSorting, PhotoLabelGroup, PhotoLabelSetting, PhotoTagSettings, PictureInfoSettings,
    QuickFilterMatchMode, Settings, SizeFormat, TerminalShellIntegration, Theme, ThemeSettings,
    TreeExpansion,
};
use fm_transport_dto::{
    CompareCaseDto, ConceptHierarchyScopeDto, ConflictPolicyDto, CustomTerminalColoursDto,
    CustomThemeDto, DateFormatDto, DefaultPaneLayoutDto, DirectoryTreeSettingsDto,
    DocumentHubSettingsDto, FilterCriteriaDto, FilterKindDto, FilterPresetDto, FilterToggleDto,
    ImagePresetDto, LanguageDto, LightboxSettingsDto, MapBasemapKindDto, MapGeocoderDto,
    MapSettingsDto, McpSecretSettingDto, McpServerSettingsDto, McpTransportSettingsDto,
    MultiRenameCaseTransformDto, MultiRenamePresetDto, MultiRenameRulesDto, MultiRenameSequenceDto,
    NameSortingDto, PhotoLabelGroupDto, PhotoLabelSettingDto, PhotoTagSettingsDto,
    PictureInfoSettingsDto, QuickFilterMatchModeDto, SavedSearchDto, SearchConceptPredicateDto,
    SearchContentPredicateDto, SearchEntryKindDto, SearchGitStatusDto, SearchModeDto,
    SearchNameModeDto, SearchNamePredicateDto, SearchQueryDto, SearchScopeDto,
    SearchSemanticPredicateDto, SemanticSearchScopeDto, SettingsDto, SizeFormatDto,
    TerminalShellIntegrationDto, ThemeDto, ThemeSettingsDto, TreeExpansionDto,
};

fn theme_to_dto(theme: Theme) -> ThemeDto {
    match theme {
        Theme::Auto => ThemeDto::Auto,
        Theme::Light => ThemeDto::Light,
        Theme::Dark => ThemeDto::Dark,
        Theme::ClaudeCode => ThemeDto::ClaudeCode,
        Theme::SolarizedLight => ThemeDto::SolarizedLight,
        Theme::SolarizedDark => ThemeDto::SolarizedDark,
        Theme::Dracula => ThemeDto::Dracula,
        Theme::Nord => ThemeDto::Nord,
        Theme::GruvboxDark => ThemeDto::GruvboxDark,
        Theme::HighContrastLight => ThemeDto::HighContrastLight,
        Theme::HighContrastDark => ThemeDto::HighContrastDark,
    }
}

fn theme_from_dto(theme: ThemeDto) -> Theme {
    match theme {
        ThemeDto::Auto => Theme::Auto,
        ThemeDto::Light => Theme::Light,
        ThemeDto::Dark => Theme::Dark,
        ThemeDto::ClaudeCode => Theme::ClaudeCode,
        ThemeDto::SolarizedLight => Theme::SolarizedLight,
        ThemeDto::SolarizedDark => Theme::SolarizedDark,
        ThemeDto::Dracula => Theme::Dracula,
        ThemeDto::Nord => Theme::Nord,
        ThemeDto::GruvboxDark => Theme::GruvboxDark,
        ThemeDto::HighContrastLight => Theme::HighContrastLight,
        ThemeDto::HighContrastDark => Theme::HighContrastDark,
    }
}

fn themes_to_dto(settings: ThemeSettings) -> ThemeSettingsDto {
    ThemeSettingsDto {
        custom: settings
            .custom
            .into_iter()
            .map(|theme| CustomThemeDto {
                id: theme.id,
                name: theme.name,
                based_on: theme_to_dto(theme.based_on),
                colours: theme.colours,
                syntax: theme.syntax,
                terminal: CustomTerminalColoursDto {
                    foreground: theme.terminal.foreground,
                    background: theme.terminal.background,
                    cursor: theme.terminal.cursor,
                    selection: theme.terminal.selection,
                    ansi: theme.terminal.ansi,
                },
            })
            .collect(),
        active_custom_id: settings.active_custom_id,
    }
}

fn themes_from_dto(settings: ThemeSettingsDto) -> ThemeSettings {
    ThemeSettings {
        custom: settings
            .custom
            .into_iter()
            .map(|theme| CustomTheme {
                id: theme.id,
                name: theme.name,
                based_on: theme_from_dto(theme.based_on),
                colours: theme.colours,
                syntax: theme.syntax,
                terminal: CustomTerminalColours {
                    foreground: theme.terminal.foreground,
                    background: theme.terminal.background,
                    cursor: theme.terminal.cursor,
                    selection: theme.terminal.selection,
                    ansi: theme.terminal.ansi,
                },
            })
            .collect(),
        active_custom_id: settings.active_custom_id,
    }
}

pub(crate) fn settings_to_dto(settings: Settings) -> SettingsDto {
    SettingsDto {
        schema_version: settings.schema_version,
        theme: theme_to_dto(settings.theme),
        language: match settings.language {
            Language::En => LanguageDto::En,
            Language::Nl => LanguageDto::Nl,
            Language::De => LanguageDto::De,
            Language::Fr => LanguageDto::Fr,
            Language::Es => LanguageDto::Es,
            Language::It => LanguageDto::It,
            Language::Pt => LanguageDto::Pt,
            Language::Pl => LanguageDto::Pl,
        },
        font_size: settings.font_size,
        row_height: settings.row_height,
        name_sorting: match settings.name_sorting {
            NameSorting::Interface => NameSortingDto::Interface,
            NameSorting::Binary => NameSortingDto::Binary,
            NameSorting::Locale => NameSortingDto::Locale,
        },
        name_sorting_locale: settings.name_sorting_locale.clone(),
        thumbnail_max_source_mib: settings.thumbnail_max_source_mib,
        remote_scan_listing_budget: settings.remote_scan_listing_budget,
        thumbnail_cache_mib: settings.thumbnail_cache_mib,
        compare_case: match settings.compare_case {
            CompareCase::Auto => CompareCaseDto::Auto,
            CompareCase::Ignore => CompareCaseDto::Ignore,
            CompareCase::Match => CompareCaseDto::Match,
        },
        compare_timestamp_tolerance_seconds: settings.compare_timestamp_tolerance_seconds,
        compare_ignore_hour_shift: settings.compare_ignore_hour_shift,
        date_format: match settings.date_format {
            DateFormat::Short => DateFormatDto::Short,
            DateFormat::Medium => DateFormatDto::Medium,
            DateFormat::Iso => DateFormatDto::Iso,
        },
        size_format: match settings.size_format {
            SizeFormat::Binary => SizeFormatDto::Binary,
            SizeFormat::Decimal => SizeFormatDto::Decimal,
            SizeFormat::Bytes => SizeFormatDto::Bytes,
        },
        show_hidden_files: settings.show_hidden_files,
        compact_toolbar: settings.compact_toolbar,
        use_system_ffmpeg: settings.use_system_ffmpeg,
        confirm_permanent_delete: settings.confirm_permanent_delete,
        confirm_file_operations: settings.confirm_file_operations,
        keep_sidecars_with_photos: settings.keep_sidecars_with_photos,
        default_conflict_policy: match settings.default_conflict_policy {
            ConflictPolicy::Ask => ConflictPolicyDto::Ask,
            ConflictPolicy::Overwrite => ConflictPolicyDto::Overwrite,
            ConflictPolicy::KeepBoth => ConflictPolicyDto::KeepBoth,
            ConflictPolicy::Skip => ConflictPolicyDto::Skip,
            ConflictPolicy::OverwriteOlder => ConflictPolicyDto::OverwriteOlder,
            ConflictPolicy::OverwriteIfSizeDiffers => ConflictPolicyDto::OverwriteIfSizeDiffers,
        },
        operation_concurrency: settings.operation_concurrency,
        default_pane_layout: match settings.default_pane_layout {
            DefaultPaneLayout::Dual => DefaultPaneLayoutDto::Dual,
            DefaultPaneLayout::Single => DefaultPaneLayoutDto::Single,
        },
        default_columns: settings.default_columns,
        column_widths: settings.column_widths,
        keybindings: settings.keybindings,
        enabled_plugins: settings.enabled_plugins,
        plugin_settings: serde_json::to_value(settings.plugin_settings)
            .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new())),
        terminal_command: settings.terminal_command,
        terminal_apps: settings
            .terminal_apps
            .into_iter()
            .map(|app| fm_transport_dto::TerminalAppDto {
                name: app.name,
                command: app.command,
            })
            .collect(),
        file_templates: settings
            .file_templates
            .into_iter()
            .map(|template| fm_transport_dto::FileTemplateDto {
                id: template.id,
                label: template.label,
                file_name: template.file_name,
                body: template.body,
                enabled: template.enabled,
                open_in_editor: template.open_in_editor,
            })
            .collect(),
        template_folder: settings.template_folder,
        editor_command: settings.editor_command,
        default_start_locations: settings.default_start_locations,
        favourite_locations: settings
            .favourite_locations
            .into_iter()
            .map(|favourite| fm_transport_dto::FavouriteLocationDto {
                label: favourite.label,
                location: favourite.location.into(),
            })
            .collect(),
        recent_locations_by_workspace: settings
            .recent_locations_by_workspace
            .into_iter()
            .map(|(workspace_id, locations)| {
                (
                    workspace_id,
                    locations.into_iter().map(Into::into).collect(),
                )
            })
            .collect(),
        multi_rename_presets: settings
            .multi_rename_presets
            .into_iter()
            .map(|preset| MultiRenamePresetDto {
                name: preset.name,
                rules: MultiRenameRulesDto {
                    search: preset.rules.search,
                    replace: preset.rules.replace,
                    use_regex: preset.rules.use_regex,
                    name_mask: preset.rules.name_mask,
                    extension_mask: preset.rules.extension_mask,
                    sequence: MultiRenameSequenceDto {
                        start: preset.rules.sequence.start,
                        step: preset.rules.sequence.step,
                        padding: preset.rules.sequence.padding,
                    },
                    case_transform: match preset.rules.case_transform {
                        MultiRenameCaseTransform::Unchanged => {
                            MultiRenameCaseTransformDto::Unchanged
                        }
                        MultiRenameCaseTransform::Upper => MultiRenameCaseTransformDto::Upper,
                        MultiRenameCaseTransform::Lower => MultiRenameCaseTransformDto::Lower,
                        MultiRenameCaseTransform::Title => MultiRenameCaseTransformDto::Title,
                    },
                },
            })
            .collect(),
        filter_presets: settings
            .filter_presets
            .into_iter()
            .map(|preset| FilterPresetDto {
                name: preset.name,
                criteria: FilterCriteriaDto {
                    name: preset.criteria.name,
                    kind: match preset.criteria.kind {
                        FilterKind::Any => FilterKindDto::Any,
                        FilterKind::File => FilterKindDto::File,
                        FilterKind::Directory => FilterKindDto::Directory,
                        FilterKind::Symlink => FilterKindDto::Symlink,
                    },
                    min_size: preset.criteria.min_size,
                    max_size: preset.criteria.max_size,
                    modified_within_days: preset.criteria.modified_within_days,
                    modified_older_than_days: preset.criteria.modified_older_than_days,
                    hidden: toggle_to_dto(preset.criteria.hidden),
                    executable: toggle_to_dto(preset.criteria.executable),
                },
            })
            .collect(),
        sync_profiles: settings
            .sync_profiles
            .into_iter()
            .map(sync_profile_to_dto)
            .collect(),
        saved_searches: settings
            .saved_searches
            .into_iter()
            .map(|saved| SavedSearchDto {
                id: saved.id,
                name: saved.name,
                pinned: saved.pinned,
                query: search_query_to_dto(saved.query),
            })
            .collect(),
        icon_theme: settings.icon_theme,
        check_for_updates_automatically: settings.check_for_updates_automatically,
        check_for_beta_updates: settings.check_for_beta_updates,
        viewer_in_separate_window: settings.viewer_in_separate_window,
        remember_folder_views: settings.remember_folder_views,
        map: map_settings_to_dto(&settings.map),
        semantic_max_source_mib: settings.semantic_max_source_mib,
        semantic_theme_root_ids: settings.semantic_theme_root_ids,
        quick_filter_match_mode: match settings.quick_filter_match_mode {
            QuickFilterMatchMode::Fuzzy => QuickFilterMatchModeDto::Fuzzy,
            QuickFilterMatchMode::Contains => QuickFilterMatchModeDto::Contains,
        },
        terminal_shell_integration: match settings.terminal_shell_integration {
            TerminalShellIntegration::Unset => TerminalShellIntegrationDto::Unset,
            TerminalShellIntegration::Enabled => TerminalShellIntegrationDto::Enabled,
            TerminalShellIntegration::Disabled => TerminalShellIntegrationDto::Disabled,
        },
        terminal_assistant: settings.terminal_assistant,
        terminal_follow_pane: settings.terminal_follow_pane,
        terminal_scrollback: settings.terminal_scrollback,
        editor_max_file_mb: settings.editor_max_file_mb,
        diff_max_file_mb: settings.diff_max_file_mb,
        editor_auto_close_brackets: settings.editor_auto_close_brackets,
        editor_show_whitespace: settings.editor_show_whitespace,
        editor_autocomplete: settings.editor_autocomplete,
        terminal_auto_run_read_only: settings.terminal_auto_run_read_only,
        terminal_allow_file_writes: settings.terminal_allow_file_writes,
        assistant_web_access: settings.assistant_web_access,
        assistant_session_memory: settings.assistant_session_memory,
        agent_friction_stats: settings.agent_friction_stats,
        agent_lessons: settings.agent_lessons,
        agent_lessons_auto_activate: settings.agent_lessons_auto_activate,
        terminal_hide_function_keys: settings.terminal_hide_function_keys,
        spring_load_delay_ms: settings.spring_load_delay_ms,
        show_function_keys: settings.show_function_keys,
        network_discovery_enabled: settings.network_discovery_enabled,
        directory_tree: DirectoryTreeSettingsDto {
            all_locations: settings.directory_tree.all_locations,
            expanded: settings
                .directory_tree
                .expanded
                .into_iter()
                .map(|expansion| TreeExpansionDto {
                    root: expansion.root,
                    uris: expansion.uris,
                })
                .collect(),
        },
        picture_info: PictureInfoSettingsDto {
            caption_fields: settings.picture_info.caption_fields,
            tooltip_enabled: settings.picture_info.tooltip_enabled,
            tooltip_delay_ms: settings.picture_info.tooltip_delay_ms,
            tooltip_fields: settings.picture_info.tooltip_fields,
        },
        lightbox: LightboxSettingsDto {
            captions_visible: settings.lightbox.captions_visible,
            caption_scale_percent: settings.lightbox.caption_scale_percent,
            thumbnails_visible: settings.lightbox.thumbnails_visible,
            slideshow_interval_ms: settings.lightbox.slideshow_interval_ms,
            advance_after_rating: settings.lightbox.advance_after_rating,
        },
        document_hub: DocumentHubSettingsDto {
            extensions: settings.document_hub.extensions,
            base_paths: settings.document_hub.base_paths,
            excluded_file_names: settings.document_hub.excluded_file_names,
            excluded_directory_names: settings.document_hub.excluded_directory_names,
            show_hidden: settings.document_hub.show_hidden,
        },
        mcp_servers: settings
            .mcp_servers
            .into_iter()
            .map(mcp_server_to_dto)
            .collect(),
        mcp_tool_search_threshold: settings.mcp_tool_search_threshold,
        agent_permissions: agent_permissions_to_dto(settings.agent_permissions),
        photo_tags: photo_tags_to_dto(settings.photo_tags),
        themes: themes_to_dto(settings.themes),
        image_presets: settings
            .image_presets
            .into_iter()
            // One written by a newer version that this one cannot read is not offered.
            .filter_map(|preset| {
                Some(ImagePresetDto {
                    name: preset.name,
                    transform: serde_json::from_value(preset.transform).ok()?,
                })
            })
            .collect(),
    }
}

fn photo_group_to_dto(group: PhotoLabelGroup) -> PhotoLabelGroupDto {
    match group {
        PhotoLabelGroup::Scene => PhotoLabelGroupDto::Scene,
        PhotoLabelGroup::Object => PhotoLabelGroupDto::Object,
        PhotoLabelGroup::Event => PhotoLabelGroupDto::Event,
        PhotoLabelGroup::DocumentType => PhotoLabelGroupDto::DocumentType,
        PhotoLabelGroup::Messaging => PhotoLabelGroupDto::Messaging,
        PhotoLabelGroup::Screenshot => PhotoLabelGroupDto::Screenshot,
    }
}

fn photo_group_from_dto(group: PhotoLabelGroupDto) -> PhotoLabelGroup {
    match group {
        PhotoLabelGroupDto::Scene => PhotoLabelGroup::Scene,
        PhotoLabelGroupDto::Object => PhotoLabelGroup::Object,
        PhotoLabelGroupDto::Event => PhotoLabelGroup::Event,
        PhotoLabelGroupDto::DocumentType => PhotoLabelGroup::DocumentType,
        PhotoLabelGroupDto::Messaging => PhotoLabelGroup::Messaging,
        PhotoLabelGroupDto::Screenshot => PhotoLabelGroup::Screenshot,
    }
}

fn photo_tags_to_dto(settings: PhotoTagSettings) -> PhotoTagSettingsDto {
    PhotoTagSettingsDto {
        labels: settings
            .labels
            .into_iter()
            .map(|label| PhotoLabelSettingDto {
                text: label.text,
                group: photo_group_to_dto(label.group),
            })
            .collect(),
        caption_reuse_window_minutes: settings.caption_reuse_window_minutes,
    }
}

fn photo_tags_from_dto(settings: PhotoTagSettingsDto) -> PhotoTagSettings {
    PhotoTagSettings {
        labels: settings
            .labels
            .into_iter()
            .map(|label| PhotoLabelSetting {
                text: label.text,
                group: photo_group_from_dto(label.group),
            })
            .collect(),
        caption_reuse_window_minutes: settings.caption_reuse_window_minutes,
    }
}

fn agent_permissions_to_dto(
    permissions: fm_settings::AgentPermissionSettings,
) -> fm_transport_dto::AgentPermissionSettingsDto {
    use fm_settings::AgentPermission;
    use fm_transport_dto::AgentPermissionDto;
    fm_transport_dto::AgentPermissionSettingsDto {
        default_mode: crate::agent::agent_host::mode_to_dto(permissions.default_mode),
        rules: permissions
            .rules
            .into_iter()
            .map(|rule| fm_transport_dto::AgentPermissionRuleDto {
                tool: rule.tool,
                pattern: rule.pattern,
                permission: match rule.permission {
                    AgentPermission::Allow => AgentPermissionDto::Allow,
                    AgentPermission::Ask => AgentPermissionDto::Ask,
                    AgentPermission::Deny => AgentPermissionDto::Deny,
                },
                learned: rule.learned,
            })
            .collect(),
        allow_commands: permissions.allow_commands,
        sandboxed_auto: permissions.sandboxed_auto,
        run_code: permissions.run_code,
        web_search_url: permissions.web_search_url,
        rule_suggestion_threshold: permissions.rule_suggestion_threshold,
    }
}

fn agent_permissions_from_dto(
    permissions: fm_transport_dto::AgentPermissionSettingsDto,
) -> fm_settings::AgentPermissionSettings {
    use fm_settings::AgentPermission;
    use fm_transport_dto::AgentPermissionDto;
    fm_settings::AgentPermissionSettings {
        default_mode: crate::agent::agent_host::mode_from_dto(permissions.default_mode),
        rules: permissions
            .rules
            .into_iter()
            .map(|rule| fm_settings::AgentPermissionRule {
                tool: rule.tool,
                pattern: rule.pattern,
                permission: match rule.permission {
                    AgentPermissionDto::Allow => AgentPermission::Allow,
                    AgentPermissionDto::Ask => AgentPermission::Ask,
                    AgentPermissionDto::Deny => AgentPermission::Deny,
                },
                learned: rule.learned,
            })
            .collect(),
        allow_commands: permissions.allow_commands,
        sandboxed_auto: permissions.sandboxed_auto,
        run_code: permissions.run_code,
        web_search_url: permissions.web_search_url,
        rule_suggestion_threshold: permissions.rule_suggestion_threshold,
    }
}

fn mcp_secrets_to_dto(entries: Vec<fm_settings::McpSecretSetting>) -> Vec<McpSecretSettingDto> {
    entries
        .into_iter()
        .map(|entry| McpSecretSettingDto {
            name: entry.name,
            secret: entry.secret,
        })
        .collect()
}

fn mcp_secrets_from_dto(entries: Vec<McpSecretSettingDto>) -> Vec<fm_settings::McpSecretSetting> {
    entries
        .into_iter()
        .map(|entry| fm_settings::McpSecretSetting {
            name: entry.name,
            secret: entry.secret,
        })
        .collect()
}

fn mcp_server_to_dto(server: fm_settings::McpServerSettings) -> McpServerSettingsDto {
    McpServerSettingsDto {
        name: server.name,
        transport: match server.transport {
            fm_settings::McpTransportSettings::Stdio { command, args, env } => {
                McpTransportSettingsDto::Stdio {
                    command,
                    args,
                    env: mcp_secrets_to_dto(env),
                }
            }
            fm_settings::McpTransportSettings::Http { url, headers } => {
                McpTransportSettingsDto::Http {
                    url,
                    headers: mcp_secrets_to_dto(headers),
                }
            }
        },
        enabled: server.enabled,
        trusted: server.trusted,
        call_timeout_seconds: server.call_timeout_secs,
    }
}

fn mcp_server_from_dto(server: McpServerSettingsDto) -> fm_settings::McpServerSettings {
    fm_settings::McpServerSettings {
        name: server.name,
        transport: match server.transport {
            McpTransportSettingsDto::Stdio { command, args, env } => {
                fm_settings::McpTransportSettings::Stdio {
                    command,
                    args,
                    env: mcp_secrets_from_dto(env),
                }
            }
            McpTransportSettingsDto::Http { url, headers } => {
                fm_settings::McpTransportSettings::Http {
                    url,
                    headers: mcp_secrets_from_dto(headers),
                }
            }
        },
        enabled: server.enabled,
        trusted: server.trusted,
        call_timeout_secs: server.call_timeout_seconds,
    }
}

pub(crate) fn settings_from_dto(settings: SettingsDto) -> Settings {
    Settings {
        schema_version: fm_settings::CURRENT_SCHEMA_VERSION,
        theme: theme_from_dto(settings.theme),
        language: match settings.language {
            LanguageDto::En => Language::En,
            LanguageDto::Nl => Language::Nl,
            LanguageDto::De => Language::De,
            LanguageDto::Fr => Language::Fr,
            LanguageDto::Es => Language::Es,
            LanguageDto::It => Language::It,
            LanguageDto::Pt => Language::Pt,
            LanguageDto::Pl => Language::Pl,
        },
        font_size: settings.font_size,
        row_height: settings.row_height,
        name_sorting: match settings.name_sorting {
            NameSortingDto::Interface => NameSorting::Interface,
            NameSortingDto::Binary => NameSorting::Binary,
            NameSortingDto::Locale => NameSorting::Locale,
        },
        name_sorting_locale: settings.name_sorting_locale.clone(),
        thumbnail_max_source_mib: settings.thumbnail_max_source_mib,
        remote_scan_listing_budget: settings.remote_scan_listing_budget,
        thumbnail_cache_mib: settings.thumbnail_cache_mib,
        compare_case: match settings.compare_case {
            CompareCaseDto::Auto => CompareCase::Auto,
            CompareCaseDto::Ignore => CompareCase::Ignore,
            CompareCaseDto::Match => CompareCase::Match,
        },
        compare_timestamp_tolerance_seconds: settings.compare_timestamp_tolerance_seconds,
        compare_ignore_hour_shift: settings.compare_ignore_hour_shift,
        date_format: match settings.date_format {
            DateFormatDto::Short => DateFormat::Short,
            DateFormatDto::Medium => DateFormat::Medium,
            DateFormatDto::Iso => DateFormat::Iso,
        },
        size_format: match settings.size_format {
            SizeFormatDto::Binary => SizeFormat::Binary,
            SizeFormatDto::Decimal => SizeFormat::Decimal,
            SizeFormatDto::Bytes => SizeFormat::Bytes,
        },
        show_hidden_files: settings.show_hidden_files,
        compact_toolbar: settings.compact_toolbar,
        use_system_ffmpeg: settings.use_system_ffmpeg,
        confirm_permanent_delete: settings.confirm_permanent_delete,
        confirm_file_operations: settings.confirm_file_operations,
        keep_sidecars_with_photos: settings.keep_sidecars_with_photos,
        default_conflict_policy: match settings.default_conflict_policy {
            ConflictPolicyDto::Ask => ConflictPolicy::Ask,
            ConflictPolicyDto::Overwrite => ConflictPolicy::Overwrite,
            ConflictPolicyDto::KeepBoth => ConflictPolicy::KeepBoth,
            ConflictPolicyDto::Skip => ConflictPolicy::Skip,
            ConflictPolicyDto::OverwriteOlder => ConflictPolicy::OverwriteOlder,
            ConflictPolicyDto::OverwriteIfSizeDiffers => ConflictPolicy::OverwriteIfSizeDiffers,
        },
        operation_concurrency: settings.operation_concurrency,
        default_pane_layout: match settings.default_pane_layout {
            DefaultPaneLayoutDto::Dual => DefaultPaneLayout::Dual,
            DefaultPaneLayoutDto::Single => DefaultPaneLayout::Single,
        },
        default_columns: settings.default_columns,
        column_widths: settings.column_widths,
        keybindings: settings.keybindings,
        enabled_plugins: settings.enabled_plugins,
        plugin_settings: serde_json::from_value(settings.plugin_settings).unwrap_or_default(),
        terminal_command: settings.terminal_command,
        terminal_apps: settings
            .terminal_apps
            .into_iter()
            .map(|app| fm_settings::TerminalApp {
                name: app.name,
                command: app.command,
            })
            .collect(),
        file_templates: settings
            .file_templates
            .into_iter()
            .map(|template| fm_settings::FileTemplate {
                id: template.id,
                label: template.label,
                file_name: template.file_name,
                body: template.body,
                enabled: template.enabled,
                open_in_editor: template.open_in_editor,
            })
            .collect(),
        template_folder: settings.template_folder,
        editor_command: settings.editor_command,
        default_start_locations: settings.default_start_locations,
        favourite_locations: settings
            .favourite_locations
            .into_iter()
            .map(|favourite| fm_settings::FavouriteLocation {
                label: favourite.label,
                location: favourite.location.into(),
            })
            .collect(),
        recent_locations_by_workspace: settings
            .recent_locations_by_workspace
            .into_iter()
            .map(|(workspace_id, locations)| {
                (
                    workspace_id,
                    locations.into_iter().map(Into::into).collect(),
                )
            })
            .collect(),
        multi_rename_presets: settings
            .multi_rename_presets
            .into_iter()
            .map(|preset| MultiRenamePreset {
                name: preset.name,
                rules: MultiRenameRules {
                    search: preset.rules.search,
                    replace: preset.rules.replace,
                    use_regex: preset.rules.use_regex,
                    name_mask: preset.rules.name_mask,
                    extension_mask: preset.rules.extension_mask,
                    sequence: MultiRenameSequence {
                        start: preset.rules.sequence.start,
                        step: preset.rules.sequence.step,
                        padding: preset.rules.sequence.padding,
                    },
                    case_transform: match preset.rules.case_transform {
                        MultiRenameCaseTransformDto::Unchanged => {
                            MultiRenameCaseTransform::Unchanged
                        }
                        MultiRenameCaseTransformDto::Upper => MultiRenameCaseTransform::Upper,
                        MultiRenameCaseTransformDto::Lower => MultiRenameCaseTransform::Lower,
                        MultiRenameCaseTransformDto::Title => MultiRenameCaseTransform::Title,
                    },
                },
            })
            .collect(),
        filter_presets: settings
            .filter_presets
            .into_iter()
            .map(|preset| FilterPreset {
                name: preset.name,
                criteria: FilterCriteria {
                    name: preset.criteria.name,
                    kind: match preset.criteria.kind {
                        FilterKindDto::Any => FilterKind::Any,
                        FilterKindDto::File => FilterKind::File,
                        FilterKindDto::Directory => FilterKind::Directory,
                        FilterKindDto::Symlink => FilterKind::Symlink,
                    },
                    min_size: preset.criteria.min_size,
                    max_size: preset.criteria.max_size,
                    modified_within_days: preset.criteria.modified_within_days,
                    modified_older_than_days: preset.criteria.modified_older_than_days,
                    hidden: toggle_from_dto(preset.criteria.hidden),
                    executable: toggle_from_dto(preset.criteria.executable),
                },
            })
            .collect(),
        sync_profiles: settings
            .sync_profiles
            .into_iter()
            .map(sync_profile_from_dto)
            .collect(),
        saved_searches: settings
            .saved_searches
            .into_iter()
            .map(|saved| fm_domain::SavedSearch {
                id: saved.id,
                name: saved.name,
                pinned: saved.pinned,
                query: search_query_from_dto(saved.query),
            })
            .collect(),
        icon_theme: settings.icon_theme,
        check_for_updates_automatically: settings.check_for_updates_automatically,
        check_for_beta_updates: settings.check_for_beta_updates,
        viewer_in_separate_window: settings.viewer_in_separate_window,
        remember_folder_views: settings.remember_folder_views,
        // Backend-owned: `update_settings` keeps the live list.
        folder_views: Vec::new(),
        map: map_settings_from_dto(settings.map),
        semantic_max_source_mib: settings.semantic_max_source_mib,
        semantic_theme_root_ids: settings.semantic_theme_root_ids,
        quick_filter_match_mode: match settings.quick_filter_match_mode {
            QuickFilterMatchModeDto::Fuzzy => QuickFilterMatchMode::Fuzzy,
            QuickFilterMatchModeDto::Contains => QuickFilterMatchMode::Contains,
        },
        terminal_shell_integration: match settings.terminal_shell_integration {
            TerminalShellIntegrationDto::Unset => TerminalShellIntegration::Unset,
            TerminalShellIntegrationDto::Enabled => TerminalShellIntegration::Enabled,
            TerminalShellIntegrationDto::Disabled => TerminalShellIntegration::Disabled,
        },
        // Backend-owned (task 0337): `update_settings` keeps the configured notes folder.
        notes_root: None,
        notes_preferences: Default::default(),
        terminal_assistant: settings.terminal_assistant,
        terminal_follow_pane: settings.terminal_follow_pane,
        terminal_scrollback: settings.terminal_scrollback,
        editor_max_file_mb: settings.editor_max_file_mb,
        diff_max_file_mb: settings.diff_max_file_mb,
        editor_auto_close_brackets: settings.editor_auto_close_brackets,
        editor_show_whitespace: settings.editor_show_whitespace,
        editor_autocomplete: settings.editor_autocomplete,
        terminal_auto_run_read_only: settings.terminal_auto_run_read_only,
        terminal_allow_file_writes: settings.terminal_allow_file_writes,
        assistant_web_access: settings.assistant_web_access,
        assistant_session_memory: settings.assistant_session_memory,
        agent_friction_stats: settings.agent_friction_stats,
        agent_lessons: settings.agent_lessons,
        agent_lessons_auto_activate: settings.agent_lessons_auto_activate,
        terminal_hide_function_keys: settings.terminal_hide_function_keys,
        spring_load_delay_ms: settings.spring_load_delay_ms,
        show_function_keys: settings.show_function_keys,
        network_discovery_enabled: settings.network_discovery_enabled,
        directory_tree: DirectoryTreeSettings {
            all_locations: settings.directory_tree.all_locations,
            expanded: settings
                .directory_tree
                .expanded
                .into_iter()
                .map(|expansion| TreeExpansion {
                    root: expansion.root,
                    uris: expansion.uris,
                })
                .collect(),
        },
        picture_info: PictureInfoSettings {
            caption_fields: settings.picture_info.caption_fields,
            tooltip_enabled: settings.picture_info.tooltip_enabled,
            tooltip_delay_ms: settings.picture_info.tooltip_delay_ms,
            tooltip_fields: settings.picture_info.tooltip_fields,
        },
        lightbox: LightboxSettings {
            captions_visible: settings.lightbox.captions_visible,
            caption_scale_percent: settings.lightbox.caption_scale_percent,
            thumbnails_visible: settings.lightbox.thumbnails_visible,
            slideshow_interval_ms: settings.lightbox.slideshow_interval_ms,
            advance_after_rating: settings.lightbox.advance_after_rating,
        },
        document_hub: DocumentHubSettings {
            extensions: settings.document_hub.extensions,
            base_paths: settings.document_hub.base_paths,
            excluded_file_names: settings.document_hub.excluded_file_names,
            excluded_directory_names: settings.document_hub.excluded_directory_names,
            show_hidden: settings.document_hub.show_hidden,
        },
        mcp_servers: settings
            .mcp_servers
            .into_iter()
            .map(mcp_server_from_dto)
            .collect(),
        mcp_tool_search_threshold: settings.mcp_tool_search_threshold,
        agent_permissions: agent_permissions_from_dto(settings.agent_permissions),
        photo_tags: photo_tags_from_dto(settings.photo_tags),
        themes: themes_from_dto(settings.themes),
        image_presets: settings
            .image_presets
            .into_iter()
            .filter_map(|preset| {
                Some(ImagePreset {
                    name: preset.name,
                    transform: serde_json::to_value(preset.transform).ok()?,
                })
            })
            .collect(),
    }
}

fn toggle_to_dto(toggle: FilterToggle) -> FilterToggleDto {
    match toggle {
        FilterToggle::Any => FilterToggleDto::Any,
        FilterToggle::Only => FilterToggleDto::Only,
        FilterToggle::Exclude => FilterToggleDto::Exclude,
    }
}

fn toggle_from_dto(toggle: FilterToggleDto) -> FilterToggle {
    match toggle {
        FilterToggleDto::Any => FilterToggle::Any,
        FilterToggleDto::Only => FilterToggle::Only,
        FilterToggleDto::Exclude => FilterToggle::Exclude,
    }
}

fn map_settings_to_dto(settings: &MapSettings) -> MapSettingsDto {
    let mut dto = MapSettingsDto {
        online_tiles: settings.online_tiles,
        remote_host: settings.basemap.remote_host(),
        geocoder: match settings.geocoder {
            MapGeocoder::None => MapGeocoderDto::None,
            MapGeocoder::Photon => MapGeocoderDto::Photon,
            MapGeocoder::Custom => MapGeocoderDto::Custom,
        },
        geocoder_url: settings.geocoder_url.clone(),
        ..MapSettingsDto::default()
    };
    match &settings.basemap {
        MapBasemap::Raster {
            url_template,
            attribution,
            max_zoom,
        } => {
            dto.basemap_kind = MapBasemapKindDto::Raster;
            dto.url_template.clone_from(url_template);
            dto.attribution.clone_from(attribution);
            dto.max_zoom = *max_zoom;
        }
        MapBasemap::Style { url, attribution } => {
            dto.basemap_kind = MapBasemapKindDto::Style;
            dto.style_url.clone_from(url);
            dto.attribution.clone_from(attribution);
        }
        MapBasemap::Pmtiles {
            location,
            attribution,
        } => {
            dto.basemap_kind = MapBasemapKindDto::Pmtiles;
            dto.pmtiles_location = Some(location.clone().into());
            dto.attribution.clone_from(attribution);
        }
    }
    dto
}

fn map_settings_from_dto(dto: MapSettingsDto) -> MapSettings {
    let basemap = match dto.basemap_kind {
        MapBasemapKindDto::Raster => MapBasemap::Raster {
            url_template: dto.url_template,
            attribution: dto.attribution,
            max_zoom: dto.max_zoom,
        },
        MapBasemapKindDto::Style => MapBasemap::Style {
            url: dto.style_url,
            attribution: dto.attribution,
        },
        MapBasemapKindDto::Pmtiles => MapBasemap::Pmtiles {
            location: dto
                .pmtiles_location
                .map(Into::into)
                .unwrap_or_else(|| fm_domain::Location {
                    provider_id: fm_domain::ProviderId::new("local"),
                    uri: String::new(),
                }),
            attribution: dto.attribution,
        },
    };
    MapSettings {
        online_tiles: dto.online_tiles,
        basemap,
        geocoder: match dto.geocoder {
            MapGeocoderDto::None => MapGeocoder::None,
            MapGeocoderDto::Photon => MapGeocoder::Photon,
            MapGeocoderDto::Custom => MapGeocoder::Custom,
        },
        geocoder_url: dto.geocoder_url,
    }
}

fn search_query_to_dto(query: fm_domain::SearchQuery) -> SearchQueryDto {
    SearchQueryDto {
        schema_version: query.schema_version,
        mode: match query.mode {
            fm_domain::SearchMode::Name => SearchModeDto::Name,
            fm_domain::SearchMode::Content => SearchModeDto::Content,
            fm_domain::SearchMode::Semantic => SearchModeDto::Semantic,
            fm_domain::SearchMode::Concept => SearchModeDto::Concept,
            fm_domain::SearchMode::Tag => SearchModeDto::Tag,
        },
        scope: SearchScopeDto {
            excluded_file_names: query.scope.excluded_file_names,
            excluded_directory_names: query.scope.excluded_directory_names,
            locations: query.scope.locations.into_iter().map(Into::into).collect(),
            recurse: query.scope.recurse,
            show_hidden: query.scope.show_hidden,
            respect_ignore_files: query.scope.respect_ignore_files,
        },
        name: query.name.map(|name| SearchNamePredicateDto {
            pattern: name.pattern,
            mode: match name.mode {
                fm_domain::SearchNameMode::Substring => SearchNameModeDto::Substring,
                fm_domain::SearchNameMode::Glob => SearchNameModeDto::Glob,
            },
            case_sensitive: name.case_sensitive,
        }),
        entry_kinds: query
            .entry_kinds
            .into_iter()
            .map(|kind| match kind {
                fm_domain::SearchEntryKind::File => SearchEntryKindDto::File,
                fm_domain::SearchEntryKind::Directory => SearchEntryKindDto::Directory,
                fm_domain::SearchEntryKind::Symlink => SearchEntryKindDto::Symlink,
            })
            .collect(),
        mime_types: query.mime_types,
        min_size_bytes: query.min_size_bytes,
        max_size_bytes: query.max_size_bytes,
        modified_after: query.modified_after,
        modified_before: query.modified_before,
        content: query.content.map(|content| SearchContentPredicateDto {
            query: content.query,
            regex: content.regex,
            case_sensitive: content.case_sensitive,
            whole_word: content.whole_word,
        }),
        semantic: query.semantic.map(|semantic| SearchSemanticPredicateDto {
            query: semantic.query,
            similar_to: semantic.similar_to.map(Into::into),
            library_id: semantic.library_id,
            scope: match semantic.scope {
                fm_domain::SemanticSearchScope::CurrentFolder => {
                    SemanticSearchScopeDto::CurrentFolder
                }
                fm_domain::SemanticSearchScope::EntireLibrary => {
                    SemanticSearchScopeDto::EntireLibrary
                }
                fm_domain::SemanticSearchScope::EnrolledRoots => {
                    SemanticSearchScopeDto::EnrolledRoots
                }
            },
            enrolled_root_ids: semantic.enrolled_root_ids,
            selected_concept: semantic.selected_concept.map(|source| {
                fm_transport_dto::SearchSemanticConceptSourceDto {
                    vocabulary_id: source.vocabulary_id,
                    concept_uri: source.concept_uri,
                }
            }),
        }),
        concept: query.concept.map(|concept| SearchConceptPredicateDto {
            vocabulary_id: concept.vocabulary_id,
            concept_uri: concept.concept_uri,
            hierarchy: match concept.hierarchy {
                fm_domain::ConceptHierarchyScope::Exact => ConceptHierarchyScopeDto::Exact,
                fm_domain::ConceptHierarchyScope::Narrower => ConceptHierarchyScopeDto::Narrower,
                fm_domain::ConceptHierarchyScope::Broader => ConceptHierarchyScopeDto::Broader,
                fm_domain::ConceptHierarchyScope::BroaderAndNarrower => {
                    ConceptHierarchyScopeDto::BroaderAndNarrower
                }
            },
            library_id: concept.library_id,
            enrolled_root_ids: concept.enrolled_root_ids,
        }),
        git_statuses: query
            .git_statuses
            .into_iter()
            .map(|status| match status {
                fm_domain::GitFileStatus::Clean => SearchGitStatusDto::Clean,
                fm_domain::GitFileStatus::Modified => SearchGitStatusDto::Modified,
                fm_domain::GitFileStatus::Staged => SearchGitStatusDto::Staged,
                fm_domain::GitFileStatus::Untracked => SearchGitStatusDto::Untracked,
                fm_domain::GitFileStatus::Ignored => SearchGitStatusDto::Ignored,
            })
            .collect(),
        tags: query.tags,
        metadata: query.metadata,
    }
}

fn search_query_from_dto(query: SearchQueryDto) -> fm_domain::SearchQuery {
    fm_domain::SearchQuery {
        schema_version: fm_domain::SEARCH_QUERY_SCHEMA_VERSION,
        mode: match query.mode {
            SearchModeDto::Name if query.schema_version == 1 && query.content.is_some() => {
                fm_domain::SearchMode::Content
            }
            SearchModeDto::Name => fm_domain::SearchMode::Name,
            SearchModeDto::Content => fm_domain::SearchMode::Content,
            SearchModeDto::Semantic => fm_domain::SearchMode::Semantic,
            SearchModeDto::Concept => fm_domain::SearchMode::Concept,
            SearchModeDto::Tag => fm_domain::SearchMode::Tag,
        },
        scope: fm_domain::SearchScope {
            excluded_file_names: query.scope.excluded_file_names,
            excluded_directory_names: query.scope.excluded_directory_names,
            locations: query.scope.locations.into_iter().map(Into::into).collect(),
            recurse: query.scope.recurse,
            show_hidden: query.scope.show_hidden,
            respect_ignore_files: query.scope.respect_ignore_files,
        },
        name: query.name.map(|name| fm_domain::SearchNamePredicate {
            pattern: name.pattern,
            mode: match name.mode {
                SearchNameModeDto::Substring => fm_domain::SearchNameMode::Substring,
                SearchNameModeDto::Glob => fm_domain::SearchNameMode::Glob,
            },
            case_sensitive: name.case_sensitive,
        }),
        entry_kinds: query
            .entry_kinds
            .into_iter()
            .map(|kind| match kind {
                SearchEntryKindDto::File => fm_domain::SearchEntryKind::File,
                SearchEntryKindDto::Directory => fm_domain::SearchEntryKind::Directory,
                SearchEntryKindDto::Symlink => fm_domain::SearchEntryKind::Symlink,
            })
            .collect(),
        mime_types: query.mime_types,
        min_size_bytes: query.min_size_bytes,
        max_size_bytes: query.max_size_bytes,
        modified_after: query.modified_after,
        modified_before: query.modified_before,
        content: query
            .content
            .map(|content| fm_domain::SearchContentPredicate {
                query: content.query,
                regex: content.regex,
                case_sensitive: content.case_sensitive,
                whole_word: content.whole_word,
            }),
        semantic: query
            .semantic
            .map(|semantic| fm_domain::SearchSemanticPredicate {
                query: semantic.query,
                similar_to: semantic.similar_to.map(Into::into),
                library_id: semantic.library_id,
                scope: match semantic.scope {
                    SemanticSearchScopeDto::CurrentFolder => {
                        fm_domain::SemanticSearchScope::CurrentFolder
                    }
                    SemanticSearchScopeDto::EntireLibrary => {
                        fm_domain::SemanticSearchScope::EntireLibrary
                    }
                    SemanticSearchScopeDto::EnrolledRoots => {
                        fm_domain::SemanticSearchScope::EnrolledRoots
                    }
                },
                enrolled_root_ids: semantic.enrolled_root_ids,
                selected_concept: semantic.selected_concept.map(|source| {
                    fm_domain::SearchSemanticConceptSource {
                        vocabulary_id: source.vocabulary_id,
                        concept_uri: source.concept_uri,
                    }
                }),
            }),
        concept: query
            .concept
            .map(|concept| fm_domain::SearchConceptPredicate {
                vocabulary_id: concept.vocabulary_id,
                concept_uri: concept.concept_uri,
                hierarchy: match concept.hierarchy {
                    ConceptHierarchyScopeDto::Exact => fm_domain::ConceptHierarchyScope::Exact,
                    ConceptHierarchyScopeDto::Narrower => {
                        fm_domain::ConceptHierarchyScope::Narrower
                    }
                    ConceptHierarchyScopeDto::Broader => fm_domain::ConceptHierarchyScope::Broader,
                    ConceptHierarchyScopeDto::BroaderAndNarrower => {
                        fm_domain::ConceptHierarchyScope::BroaderAndNarrower
                    }
                },
                library_id: concept.library_id,
                enrolled_root_ids: concept.enrolled_root_ids,
            }),
        git_statuses: query
            .git_statuses
            .into_iter()
            .map(|status| match status {
                SearchGitStatusDto::Clean => fm_domain::GitFileStatus::Clean,
                SearchGitStatusDto::Modified => fm_domain::GitFileStatus::Modified,
                SearchGitStatusDto::Staged => fm_domain::GitFileStatus::Staged,
                SearchGitStatusDto::Untracked => fm_domain::GitFileStatus::Untracked,
                SearchGitStatusDto::Ignored => fm_domain::GitFileStatus::Ignored,
            })
            .collect(),
        tags: query.tags,
        metadata: query.metadata,
    }
}

#[cfg(test)]
mod semantic_source_tests {
    use super::*;

    #[test]
    fn selected_concept_identity_survives_saved_semantic_query_mapping() {
        let query = SearchQueryDto {
            schema_version: fm_domain::SEARCH_QUERY_SCHEMA_VERSION,
            mode: SearchModeDto::Semantic,
            scope: SearchScopeDto {
                excluded_file_names: Vec::new(),
                excluded_directory_names: Vec::new(),
                locations: Vec::new(),
                recurse: true,
                show_hidden: false,
                respect_ignore_files: false,
            },
            name: None,
            entry_kinds: Vec::new(),
            mime_types: Vec::new(),
            min_size_bytes: None,
            max_size_bytes: None,
            modified_after: None,
            modified_before: None,
            content: None,
            semantic: Some(SearchSemanticPredicateDto {
                query: "Mental stress".into(),
                similar_to: None,
                library_id: "library-1".into(),
                scope: SemanticSearchScopeDto::EntireLibrary,
                enrolled_root_ids: Vec::new(),
                selected_concept: Some(fm_transport_dto::SearchSemanticConceptSourceDto {
                    vocabulary_id: "unesco-psychology".into(),
                    concept_uri: "http://vocabularies.unesco.org/thesaurus/concept13013".into(),
                }),
            }),
            concept: None,
            git_statuses: Vec::new(),
            tags: Vec::new(),
            metadata: Default::default(),
        };
        assert_eq!(
            search_query_to_dto(search_query_from_dto(query.clone())),
            query
        );
    }

    #[test]
    fn older_semantic_queries_without_source_identity_still_load() {
        let query: SearchSemanticPredicateDto = serde_json::from_value(serde_json::json!({
            "query": "reports",
            "libraryId": "library-1",
            "scope": "entireLibrary"
        }))
        .expect("older semantic query");
        assert_eq!(query.selected_concept, None);
    }
}

#[cfg(test)]
mod filter_preset_tests {
    use super::*;

    #[test]
    fn filter_presets_survive_the_dto_round_trip() {
        let settings = Settings {
            filter_presets: vec![FilterPreset {
                name: "Scripts".into(),
                criteria: FilterCriteria {
                    name: "*.sh".into(),
                    kind: FilterKind::File,
                    min_size: Some(1),
                    max_size: Some(4096),
                    modified_within_days: Some(7),
                    modified_older_than_days: Some(1),
                    hidden: FilterToggle::Exclude,
                    executable: FilterToggle::Only,
                },
            }],
            ..Settings::default()
        };
        let round_tripped = settings_from_dto(settings_to_dto(settings.clone()));
        assert_eq!(round_tripped.filter_presets, settings.filter_presets);
    }

    #[test]
    fn lightbox_settings_round_trip_through_the_dto() {
        assert_eq!(
            settings_to_dto(Settings::default()).lightbox,
            LightboxSettingsDto::default()
        );
        let mut settings = Settings::default();
        settings.lightbox.caption_scale_percent = 150;
        settings.lightbox.thumbnails_visible = true;
        let back = settings_from_dto(settings_to_dto(settings.clone()));
        assert_eq!(back.lightbox, settings.lightbox);
    }

    #[test]
    fn picture_info_defaults_agree_between_settings_and_dto_and_round_trip() {
        let defaults = Settings::default();
        assert_eq!(
            settings_to_dto(defaults.clone()).picture_info,
            PictureInfoSettingsDto::default()
        );

        let settings = Settings {
            picture_info: PictureInfoSettings {
                caption_fields: vec!["camera".into()],
                tooltip_enabled: false,
                tooltip_delay_ms: 250,
                tooltip_fields: vec!["iso".into(), "flash".into()],
            },
            ..Settings::default()
        };
        let round_tripped = settings_from_dto(settings_to_dto(settings.clone()));
        assert_eq!(round_tripped.picture_info, settings.picture_info);
    }

    #[test]
    fn document_hub_defaults_agree_between_settings_and_dto_and_round_trip() {
        assert_eq!(
            settings_to_dto(Settings::default()).document_hub,
            DocumentHubSettingsDto::default()
        );

        let settings = Settings {
            document_hub: DocumentHubSettings {
                extensions: vec!["pdf".into(), "odt".into()],
                base_paths: vec!["/Users/me/Work".into(), "/Users/me/Photos".into()],
                show_hidden: true,
                ..DocumentHubSettings::default()
            },
            ..Settings::default()
        };
        let round_tripped = settings_from_dto(settings_to_dto(settings.clone()));
        assert_eq!(round_tripped.document_hub, settings.document_hub);
    }
}
