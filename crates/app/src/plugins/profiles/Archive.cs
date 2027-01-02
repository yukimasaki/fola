using System;
using System.IO;
using System.Security.Cryptography;
using System.IO.Compression;
using System.Linq;
using System.Collections.Generic;
using System.Windows.Forms;
using System.Text;
using Map = System.Collections.Generic.Dictionary<string, object>;

static partial class Program
{
    static string[] labels =
    {
        Program.T("profile.identity"),
        Program.T("profile.appearance"),
        Program.T("profile.favorites"),
        Program.T("profile.workspaces"),
        Program.T("profile.pins"),
        Program.T("profile.extensions"),
        Program.T("profile.shortcuts"),
        Program.T("profile.background"),
        Program.T("profile.views"),
        Program.T("profile.tabs"),
        Program.T("profile.recent"),
        Program.T("profile.searches"),
        Program.T("profile.ratings"),
        Program.T("profile.mask_export")
    };
    static string[] fields =
    {
        "",
        "theme dark_shade density accent tint material font font_fallback background_image background_opacity background_anchor background_scale ui_scale sidebar_width sidebar_collapsed sidebar_order hidden_sections sidebar_split preview_pane preview_width default_view default_icon_size sort_by sort_descending show_extensions show_hidden show_thumbnails zip_cover column_order column_widths " +
        "glass_style frosted_glass glass_opacity glass_strength glass_angle scroll_ends scroll_markers tile_names tile_images tile_fixed tile_size_px tile_frame tile_art tool_art " +
        "status_marks tags_on status_chip sidebar_peek sidebar_follow tag_names show_checkboxes group_rows group_folders_own details_tree full_dates decimal_sizes kb_sizes file_icons folders " +
        "show_modified show_type show_size show_created show_extension show_attributes show_link_target show_dimensions show_length show_bitrate font_weight text_size network_thumbnails folder_sizes hide_dotfiles show_protected group_by preview_room preview_split look_width look_height column_view_widths " +
        "collapsed_sections hidden_places sidebar_foot pane_bar_order pane_bar_hidden nav_hidden nav_sidebar_top home_hidden home_folded",
        "pinned favorites favorite_files favorite_names favorite_groups favorite_icons place_names recycle_pinned place_order",
        "",
        "",
        "disabled_plugins title_highlight tab_design active_tab_strength multi_row_tabs top_tab_width fit_tab_titles tab_parents tab_parent_width tab_parent_scale tab_parent_smart tab_parent_grow top_ui tab_rows tab_icons tab_progress tab_flow transfer_toast drag_choices tab_mru tab_insert tab_after tab_force tab_close_delay tab_undo show_top_pin remember_top middle_click_foreground tab_layout tab_strip_place hover_enabled hover_name_only hover_list hover_icons hover_photos image_rtl archive_rtl hover_pin_button hover_folders hover_tabs tab_hover_delay_ms hover_delay_ms folder_close_delay_ms hover_inactive hover_order hover_reverse hover_placement pane_grid pane_order pane_reverse tab_minimum file_style thumb_start thumb_images thumb_video thumb_zip thumb_pdf thumb_folders jump_explorer folder_menu_width folder_menu_fit folder_menu_max_width hover_media_width history_limit confirm_organize scrollbar_opacity picker_exclude " +
        "hover_archive_pair hover_sidebar preview_info_hidden hover_disabled_types hover_grid pane_placement video_volume video_muted group_children group_duplicates " +
        "fast_copy fast_recycle queue_same_drive verify_copies confirm_recycle warn_extension_change drag_default double_click_up single_click point_to_select swipe_nav " +
        "double_click_closes_tab one_tab_per_folder new_tab new_tab_folder last_tab nav_scope archives_as_folders search_default search_skip_build_dirs " +
        "home_recent_files remember_commands remember_folders search_history",
        "shortcuts",
        "background_transparent background_tolerance background_edges",
        "child_sorts folder_hidden marker_modes folder_options remember_folder_views",
        "",
        "history_policy history_tabs recent history_files history_file_times picker_places",
        "",
        "rating_plugin show_rating rating_auto",
        "masking"
    };
    static string[] shared = "shortcuts tab_design active_tab_strength tab_layout tab_strip_place top_tab_width multi_row_tabs fit_tab_titles tab_parents tab_parent_width tab_parent_scale tab_parent_smart tab_parent_grow middle_click_foreground scrollbar_opacity double_click_closes_tab one_tab_per_folder single_click point_to_select swipe_nav drag_default drag_choices confirm_recycle double_click_up hover_delay_ms".Split(' ');
    static Map ReadSettings(string key)
    {
        var file = Path.Combine(Dir(key), "settings.json");
        return File.Exists(file) ? js.Deserialize<Map>(File.ReadAllText(file)) : new Map();
    }

    // Export the same archive format as before the split into session.json.
    // On restore the native session loader migrates these keys on first launch.
    static Map ReadForArchive(string key)
    {
        var s = ReadSettings(key);
        var path = Path.Combine(Dir(key), "session.json");
        if (File.Exists(path))
        {
            var state = js.Deserialize<Map>(File.ReadAllText(path));
            foreach (var name in new[] { "session_windows", "recent" })
                if (!s.ContainsKey(name) && state.ContainsKey(name)) s[name] = state[name];
            object windows;
            if (!s.ContainsKey("session") && s.TryGetValue("session_windows", out windows) &&
                windows is System.Collections.IEnumerable)
            {
                var first = ((System.Collections.IEnumerable)windows).OfType<Map>().FirstOrDefault();
                if (first != null) s["session"] = first;
            }
        }
        return s;
    }

    static void WriteSettings(string key, Map s)
    {
        Json(Path.Combine(Dir(key), "settings.json"), s);
    }

    static Map Initial()
    {
        var s = new Map
        {
            {
                "start_location",
                "last_session"
            },
            {
                "onboarding_done",
                true
            },
            {
                "onboarding_offered",
                true
            },
            {
                "start_menu_offered",
                true
            },
            // Omit favorites to use the six known folders. An empty array means
            // the user explicitly removed them all (also used for guests).
            {
                "pinned",
                new object[0]
            }
        };
        var source = ReadSettings(id);
        foreach (var k in shared.Concat(new[] { "language", "version", "open_folders_in_arke", "win_e_opens_arke", "autostart", "start_menu", "autoplay_drives", "autoplay_phones", "autoplay_tabs" }))
            if (source.ContainsKey(k))
                s[k] = source[k];
        return s;
    }

    static Map[] WindowsOf(Map data)
    {
        object value;
        if (data.TryGetValue("session_windows", out value) && value is System.Collections.IEnumerable)
            return ((System.Collections.IEnumerable)value).OfType<Map>().ToArray();
        if (data.TryGetValue("session", out value) && value is Map)
            return new[] { (Map)value };
        return new Map[0];
    }

    static Map[] Tabs(Map window)
    {
        object tabs;
        if (window != null && window.TryGetValue("tabs", out tabs) && tabs is System.Collections.IEnumerable)
            return ((System.Collections.IEnumerable)tabs).OfType<Map>().ToArray();
        return new Map[0];
    }

    static bool Pinned(Map tab)
    {
        object flag;
        return (tab.TryGetValue("pinned", out flag) && true.Equals(flag)) ||
               (tab.TryGetValue("isark_locked", out flag) && true.Equals(flag));
    }

    static Map ActiveTab(Map window, Map[] tabs)
    {
        object index;
        int i = window != null && window.TryGetValue("active", out index) && index is int ? (int)index : 0;
        return i >= 0 && i < tabs.Length ? tabs[i] : null;
    }

    static void CopyTabs(Map from, Map to, bool pins, bool regular, bool exporting)
    {
        if (!from.ContainsKey("session_windows") && !from.ContainsKey("session"))
            return;
        var source = WindowsOf(from);
        var result = new List<Map>();
        if (pins && regular)
        {
            result.AddRange(source);
            if (from.ContainsKey("desktop_sessions"))
                to["desktop_sessions"] = from["desktop_sessions"];
            else
                to.Remove("desktop_sessions");
        }
        else
        {
            // Keep empty slots in a partial archive so window N still targets
            // window N. Never export unrelated workspace names or tab indices.
            var target = exporting ? new Map[0] : WindowsOf(to);
            for (int i = 0; i < Math.Max(source.Length, target.Length); i++)
            {
                var src = source.ElementAtOrDefault(i);
                var dst = target.ElementAtOrDefault(i);
                var incoming = Tabs(src);
                var current = Tabs(dst);
                var pinnedTabs = pins ? incoming : current;
                var others = regular ? incoming : current;
                var tabs = pinnedTabs.Where(Pinned).Concat(others.Where(x => !Pinned(x))).ToArray();
                if (!exporting && tabs.Length == 0)
                    continue;
                var window = dst == null ? new Map() : new Map(dst);
                int active = Array.IndexOf(tabs, ActiveTab(dst, current));
                if (active < 0)
                    active = Array.IndexOf(tabs, ActiveTab(src, incoming));
                window["tabs"] = tabs;
                window["active"] = Math.Max(0, active);
                if (!tabs.SequenceEqual(current))
                {
                    window.Remove("split");
                    window.Remove("workspace");
                }
                result.Add(window);
            }
        }
        // Rust imports session_windows even over a populated session.json.
        // Keep the single-window alias for older readers.
        to["session_windows"] = result.ToArray();
        var first = result.FirstOrDefault(w => Tabs(w).Length > 0);
        if (first == null)
            to.Remove("session");
        else
            to["session"] = first;
    }

    static void CopyFields(Map from, Map to, bool[] choices, bool exporting)
    {
        for (int i = 1; i < Math.Min(labels.Length, choices.Length); i++)
            if (choices[i])
                foreach (var k in fields[i].Split(' '))
                    if (k != "" && from.ContainsKey(k))
                        to[k] = from[k];
        // Saved presets and the last search are separate selections. An absent
        // key in an older archive never means "replace with an empty list".
        bool history = choices.Length > 11 && choices[11];
        if ((choices[5] || history) && from.ContainsKey("search_filters"))
        {
            var filters = from["search_filters"] as Map;
            if (filters == null) throw new InvalidDataException(T("profile.invalid"));
            var existing = !exporting && to.ContainsKey("search_filters") ? to["search_filters"] as Map : null;
            var copy = existing == null ? new Map() : new Map(existing);
            if (choices[5])
            {
                SavedCount(filters);
                foreach (var key in new[] { "saved", "inherit" })
                    if (filters.ContainsKey(key)) copy[key] = filters[key];
            }
            if (history && filters.ContainsKey("last")) copy["last"] = filters["last"];
            if (copy.Count > 0) to["search_filters"] = copy;
        }
        if (choices[4] || choices[9])
            CopyTabs(from, to, choices[4], choices[9], exporting);

        if (exporting && !choices[7])
            to.Remove("background_image");
    }

    // Keep recording limits on new profiles even when the history itself was
    // excluded. Path rules stay local unless history was explicitly selected.
    static void NewProfilePolicy(Map source, Map output, bool[] choices)
    {
        object raw;
        if (!choices[5] || choices[10] || !source.TryGetValue("history_policy", out raw)) return;
        var policy = raw as Map;
        if (policy == null) throw new InvalidDataException(T("profile.invalid"));
        var safe = new Map();
        foreach (var key in new[] { "files", "tabs", "purge_old", "recursive" })
            if (policy.TryGetValue(key, out raw) && raw is bool) safe[key] = raw;
        foreach (var key in new[] { "windows", "generations", "minutes" })
            if (policy.TryGetValue(key, out raw) && raw is int && (int)raw >= 0 && (int)raw <= UInt16.MaxValue)
                safe[key] = raw;
        if (safe.Count > 0) output["history_policy"] = safe;
    }

    static void DuplicateSettings(Map source, Map output)
    {
        var choices = Preset(false);
        choices[9] = choices[10] = choices[11] = choices[RatingsSection] = false;
        CopyFields(source, output, choices, false);
        // This is a local copy. Preserve both exclusion rules and masking,
        // never the actual records or the last search.
        if (source.ContainsKey("history_policy")) output["history_policy"] = source["history_policy"];
    }

    static void Duplicate(Profile source)
    {
        var name = Input(Program.T("profile.duplicate"), Program.T("profile.new_name"), Program.T("profile.copy_of").Replace("#p", source.Name));
        if (name == null || !Unique(name.Trim(), null))
            return;
        EditData(source, source.RequireCopy, () =>
        {
            var p = new Profile
            {
                Id = Guid.NewGuid().ToString("N"),
                Name = name.Trim(),
                Color = source.Color,
                Icon = source.Icon,
                Independent = source.Independent,
                Tint = source.Tint
            };
            var s = Initial();
            DuplicateSettings(ReadForArchive(source.Id), s);
            WriteSettings(p.Id, s);
            foreach (var file in new[]
            {
                "folder_views.json",
                "workspaces.json"
            }

            )
            {
                var path = Path.Combine(Dir(source.Id), file);
                if (File.Exists(path))
                    File.Copy(path, Path.Combine(Dir(p.Id), file));
            }

            cat.Items.Insert(cat.Items.Count - 1, p);
            Save();
        });
    }

    // The manifest carries the effective switches. A preset only supplies defaults.
    static bool[] Preset(bool move, bool[] available = null)
    {
        return Enumerable.Range(0, labels.Length)
            .Select(i => (!move || i < 8) && (available == null || available[i])).ToArray();
    }

    static bool[] InitialSections(Meta meta, bool[] available)
    {
        if (meta == null) return Preset(false);
        if (meta.Purpose != null) return (bool[])available.Clone();
        // Legacy v1-v3 files had no purpose. Keep their conservative import defaults.
        return Enumerable.Range(0, labels.Length)
            .Select(i => available[i] && (i < 9 || i == RatingsSection)).ToArray();
    }

    static Answer Choices(Meta meta, bool[] available, Answer previous, string detail, string[] drives, Profile[] destinations)
    {
        bool importing = meta != null;
        var targets = new[] { T("profile.new") };
        if (importing)
            targets = targets.Concat(destinations.Select(p => T("profile.overwrite").Replace("#p", p.Name))).ToArray();
        var selected = previous == null ? InitialSections(meta, available) : previous.selected;
        bool move = previous != null ? previous.move : importing && meta.Purpose == "move";
        var backup = Preset(false, available);
        var migration = Preset(true, available);
        var result = Prompt(importing ? "import" : "export",
            T(importing ? "profile.import_items" : "profile.export_items"),
            T(importing ? "profile.running" : "profile.warning"), previous == null ? "" : previous.text,
            new { labels, targets, selected, available, move, backup, migration, detail, drives,
                dest = previous == null ? 0 : previous.target, target = T("profile.target"), remap = T("profile.remap") });
        if (result == null || result.selected == null || result.selected.Length != labels.Length ||
            result.target < 0 || result.target >= targets.Length) return null;
        if (importing)
            for (int i = 0; i < available.Length; i++) result.selected[i] &= available[i];
        return result;
    }

    const int MaxArchiveItem = 32 * 1024 * 1024;

    static void Put(ZipArchive z, string path, byte[] bytes)
    {
        if (bytes.Length > MaxArchiveItem)
            throw new InvalidDataException(Program.T("profile.limit"));
        using (var stream = z.CreateEntry(path).Open())
            stream.Write(bytes, 0, bytes.Length);
    }

    static byte[] Get(ZipArchive z, string path)
    {
        var e = z.GetEntry(path);
        if (e == null || e.Length > MaxArchiveItem)
            throw new InvalidDataException(Program.T("profile.invalid"));
        using (var s = e.Open())
        {
            var bytes = new byte[(int)e.Length];
            int n = 0;
            while (n < bytes.Length)
            {
                int k = s.Read(bytes, n, bytes.Length - n);
                if (k == 0)
                    throw new EndOfStreamException();
                n += k;
            }

            if (s.ReadByte() != -1)
                throw new InvalidDataException();
            return bytes;
        }
    }

    public class Meta
    {
        public int Version = 1;
        public List<Profile> Profiles = new List<Profile>();
        public bool[] Sections;
        // Optional additions, still readable by older v1/v2/v3 helpers.
        public string Purpose;
        public Dictionary<string, string> Known;
        public Dictionary<string, string> Volumes;
    }

    static IEnumerable<string> ViewPaths(Map views, bool layouts)
    {
        object value;
        if (!views.TryGetValue(layouts ? "folders" : "options", out value)) yield break;
        if (!layouts && value is Map)
            foreach (var path in ((Map)value).Keys) yield return path;
        if (layouts && value is System.Collections.IEnumerable)
            foreach (var row in ((System.Collections.IEnumerable)value).OfType<Map>())
                if (row.TryGetValue("path", out value) && value is string) yield return (string)value;
    }

    sealed class ViewTotals
    {
        readonly HashSet<string> paths = new HashSet<string>(PathComparison);
        public IEnumerable<string> Paths { get { return paths; } }
        int count;
        long bytes;
        public void AddLegacy(Map settings)
        {
            foreach (string key in new[] { "folder_options", "folder_hidden", "marker_modes", "child_sorts" })
            {
                object value;
                if (!settings.TryGetValue(key, out value) || value == null) continue;
                bytes += utf.GetByteCount(js.Serialize(value));
                if (value is Map)
                    foreach (var path in ((Map)value).Keys) paths.Add(PathKey(path) ?? path);
            }
        }
        public bool Add(Map views, int size)
        {
            bool packed = OpenViewTable(views) != null;
            bytes += size;
            foreach (var path in ViewPaths(views, false).Concat(ViewPaths(views, true)))
                paths.Add(PathKey(path) ?? path);
            return packed;
        }
        public void NextProfile() { count += paths.Count; paths.Clear(); }
        public string Describe()
        {
            return T("profile.views") + "  " + T("profile.view_count").Replace("#n", count.ToString("N0"))
                + "  ·  " + (bytes < 1024 ? bytes + " B" : bytes < 1048576 ?
                    (bytes / 1024d).ToString("N1") + " KiB" : (bytes / 1048576d).ToString("N2") + " MiB");
        }
    }

    static string ViewSummary(Profile one)
    {
        var totals = new ViewTotals();
        // Protected profiles are counted only inside their authenticated export.
        foreach (var p in Normal().Where(x => one == null || x == one))
        {
            if (p.Auth != 0) return "";
            try
            {
                totals.AddLegacy(ReadSettings(p.Id));
                string path = Path.Combine(Dir(p.Id), Files[8]);
                if (File.Exists(path))
                {
                    if (new FileInfo(path).Length > MaxArchiveItem) return "";
                    var data = File.ReadAllBytes(path);
                    totals.Add(js.Deserialize<Map>(utf.GetString(data)), data.Length);
                }
                totals.NextProfile();
            }
            catch (Exception e)
            {
                // A broken optional file must not prevent exporting other sections.
                if (!(e is IOException || e is UnauthorizedAccessException ||
                      e is InvalidDataException || e is ArgumentException || e is InvalidOperationException)) throw;
                return "";
            }
        }
        return totals.Describe();
    }

    static void Export(Profile one)
    {
        var summary = ViewSummary(one);
        var choice = Choices(null, null, null, summary, new string[0], null);
        if (choice == null) return;
        using (var f = new SaveFileDialog
        {
            Filter = "Flutto " + Program.T("plugins.profiles") + "|*.fluttoprofile",
            FileName = one == null ? "Flutto-backup" : "Flutto-profile"
        }

        )
        {
            if (f.ShowDialog() != DialogResult.OK)
                return;
            ExportArchive(one, choice.selected, f.FileName, choice.move, Ask, summary);
        }
    }

    static void ExportArchive(Profile one, bool[] opts, string destination, bool move = false, Func<string, bool> review = null, string summary = "")
    {
        var sourceInfo = new SourceInfo(KnownFolders());
        var totals = new ViewTotals();
        var tmp = destination + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            using (var z = ZipFile.Open(tmp, ZipArchiveMode.Create))
            {
                var meta = new Meta
                {
                    Purpose = move ? "move" : "backup",
                    Version = opts[13] ? 3 : opts[RatingsSection] ? 2 : 1,
                    Sections = opts.Take(opts[13] ? labels.Length : opts[RatingsSection] ? 13 : RatingsSection).ToArray()
                };
                foreach (var p in Normal().Where(x => one == null || x == one))
                {
                    bool ok = false;
                    EditData(p, p.RequireExport, () =>
                    {
                        var key = meta.Profiles.Count + "/";
                        meta.Profiles.Add(opts[0] ? new Profile { Name = p.Name, Color = p.Color, Icon = p.Icon, Tint = p.Tint, Independent = p.Independent, Apps = p.Apps } : new Profile { Name = Program.T("profile.import") });
                        var data = ReadForArchive(p.Id);
                        var s = new Map();
                        CopyFields(data, s, opts, true);
                        NewProfilePolicy(data, s, opts);
                        if (opts[RatingsSection])
                            Put(z, key + "ratings.tsv", ExportRatings(p.Id, s, sourceInfo));
                        if (opts[7] && data.ContainsKey("background_image"))
                        {
                            string path = data["background_image"] as string;
                            if (File.Exists(path) && new FileInfo(path).Length <= MaxArchiveItem && ImageType(Path.GetExtension(path)))
                            {
                                var name = "assets/background" + Path.GetExtension(path).ToLowerInvariant();
                                Put(z, key + name, File.ReadAllBytes(path));
                                s["background_image"] = name;
                            }
                            else
                                s.Remove("background_image");
                        }

                        sourceInfo.Observe(s);
                        totals.AddLegacy(s);
                        Put(z, key + "settings.json", utf.GetBytes(js.Serialize(s)));
                        foreach (var entry in Files)
                            if (opts[entry.Key])
                            {
                                var src = Path.Combine(Dir(p.Id), entry.Value);
                                if (!File.Exists(src)) continue;
                                var bytes = File.ReadAllBytes(src);
                                var value = js.DeserializeObject(utf.GetString(bytes));
                                if (entry.Key == 8 && totals.Add(value as Map, bytes.Length))
                                {
                                    // Older helpers must reject a table they cannot remap.
                                    meta.Version = 4;
                                    meta.Sections = opts.ToArray();
                                }
                                sourceInfo.Observe(value);
                                Put(z, key + entry.Value, bytes);
                            }

                        totals.NextProfile();
                        ok = true;
                    });
                    if (!ok)
                        return;
                }

                sourceInfo.Complete(meta);
                Put(z, "manifest.json", utf.GetBytes(js.Serialize(meta)));
            }

            // First point where all selected, possibly protected profiles have been read
            // and re-sealed. Cancellation leaves an existing backup untouched.
            if (opts[8] && review != null && totals.Describe() != summary && !review(totals.Describe() + "\n" + T("profile.warning"))) return;
            CommitArchive(tmp, destination);
        }
        finally
        {
            if (File.Exists(tmp))
                File.Delete(tmp);
        }
    }

    static void CheckArchiveLimits(int count, long bytes)
    {
        if (count > 512 || bytes > 256L * 1024 * 1024)
            throw new InvalidDataException(T("profile.limit"));
    }

    static Meta ReadManifest(ZipArchive z, out bool[] available)
    {
        CheckArchiveLimits(z.Entries.Count, 0);
        if (z.Entries.Any(e => e.Length > MaxArchiveItem))
            throw new InvalidDataException(T("profile.limit"));
        CheckArchiveLimits(z.Entries.Count, z.Entries.Sum(e => e.Length));
        var meta = js.Deserialize<Meta>(utf.GetString(Get(z, "manifest.json")));
        available = AvailableSections(meta);
        // A real profile always owns one settings entry, even with no sections selected.
        // Bound work by the same ZIP limits for save and restore, independent of catalog size.
        if (meta.Profiles.Count >= z.Entries.Count ||
            z.Entries.Select(e => e.FullName).Distinct(StringComparer.Ordinal).Count() != z.Entries.Count)
            throw new InvalidDataException(T("profile.invalid"));
        for (int i = 0; i < meta.Profiles.Count; i++)
            if (meta.Profiles[i] == null || z.GetEntry(i + "/settings.json") == null)
                throw new InvalidDataException(T("profile.invalid"));
        return meta;
    }

    static void CommitArchive(string tmp, string destination)
    {
        bool[] available;
        using (var z = ZipFile.OpenRead(tmp))
            ReadManifest(z, out available);
        if (File.Exists(destination))
            File.Replace(tmp, destination, null);
        else
            File.Move(tmp, destination);
    }

    static bool ImageType(string ext)
    {
        return new[]
        {
            ".png",
            ".jpg",
            ".jpeg",
            ".webp",
            ".bmp",
            ".gif"
        }.Contains(ext.ToLowerInvariant());
    }

    static Dictionary<int, string> Files = new Dictionary<int, string>
    {
        {
            3,
            "workspaces.json"
        },
        {
            8,
            "folder_views.json"
        },
        { 9, "tab-history.json" },
        {
            11,
            "search_history.json"
        }
    };
    static bool[] AvailableSections(Meta meta)
    {
        if (meta == null || meta.Sections == null || meta.Profiles == null ||
            (meta.Purpose != null && meta.Purpose != "backup" && meta.Purpose != "move") ||
            (meta.Volumes != null && meta.Volumes.Count > 26) || (meta.Known != null && meta.Known.Count > 64) ||
            meta.Profiles.Count < 1 ||
            !(meta.Version == 1 && meta.Sections.Length == RatingsSection ||
              meta.Version == 2 && meta.Sections.Length == 13 ||
              (meta.Version == 3 || meta.Version == 4) && meta.Sections.Length == labels.Length))
            throw new InvalidDataException(T("profile.invalid"));
        var available = new bool[labels.Length];
        meta.Sections.CopyTo(available, 0);
        return available;
    }

    static void Import(string archive = null)
    {
        if (archive == null)
        {
            using (var dialog = new OpenFileDialog { Filter = "Flutto " + Program.T("plugins.profiles") + "|*.fluttoprofile;*.isarkprofile" })
            {
                if (dialog.ShowDialog() != DialogResult.OK)
                    return;
                archive = dialog.FileName;
            }
        }
        if (String.IsNullOrWhiteSpace(archive) || !Path.IsPathRooted(archive)
            || (!String.Equals(Path.GetExtension(archive), ".fluttoprofile", StringComparison.OrdinalIgnoreCase)
                && !String.Equals(Path.GetExtension(archive), ".isarkprofile", StringComparison.OrdinalIgnoreCase))
            || !File.Exists(archive))
        {
            Warn(Program.T("profile.invalid_archive"));
            return;
        }
        RestoreArchive(archive);
    }

    static void RestoreArchive(string archive)
    {
        using (var z = ZipFile.OpenRead(archive))
        {
            bool[] available;
            var meta = ReadManifest(z, out available);
            Answer answer = null;
            var hints = DriveHints(meta);
            // Keep the index stable on retry. Also recheck Running just before applying.
            var destinations = meta.Profiles.Count == 1
                ? Normal().Where(p => p.Id != id && !Running(p.Id)).ToArray() : new Profile[0];
            while ((answer = Choices(meta, available, answer, "", hints, destinations)) != null)
            {
                var dest = answer.target == 0 ? null : destinations[answer.target - 1];
                if (RestoreProfiles(z, meta, available, answer.selected, dest, answer.text, answer.move, Review)) return;
            }
        }
    }

    sealed class Incoming
    {
        public Map Settings;
        public Dictionary<string, byte[]> Files = new Dictionary<string, byte[]>();
        public Dictionary<string, int> Ratings;
    }

    static Incoming Prepare(ZipArchive z, string key, bool[] opts, Transfer plan)
    {
        var item = new Incoming();
        var raw = js.Deserialize<Map>(utf.GetString(Get(z, key + "settings.json")));
        if (raw == null) throw new InvalidDataException(T("profile.invalid"));
        // Don't probe, remap or disclose paths from unchecked sections, even for mixed windows.
        var selected = new Map();
        CopyFields(raw, selected, opts, true);
        NewProfilePolicy(raw, selected, opts);
        selected.Remove("background_image");
        plan.CheckFavorites(selected);
        item.Settings = (Map)plan.Remap(selected);
        foreach (var entry in Files)
            if (opts[entry.Key] && z.GetEntry(key + entry.Value) != null)
            {
                var value = js.DeserializeObject(utf.GetString(Get(z, key + entry.Value)));
                Map table = null;
                if (entry.Key == 8)
                {
                    table = OpenViewTable(value as Map);
                    plan.CheckFolders((Map)value);
                }
                value = plan.Remap(value);
                if (table != null) CloseViewTable((Map)value, table);
                var bytes = utf.GetBytes(js.Serialize(value));
                if (bytes.Length > MaxArchiveItem) throw new InvalidDataException(T("profile.limit"));
                item.Files[entry.Value] = bytes;
            }
        object image;
        var bg = raw.TryGetValue("background_image", out image) ? image as string : null;
        if (opts[7] && bg != null && bg == "assets/background" + Path.GetExtension(bg) && ImageType(Path.GetExtension(bg)))
        {
            var leaf = "background-" + Guid.NewGuid().ToString("N") + Path.GetExtension(bg);
            item.Files[leaf] = Get(z, key + bg);
            item.Settings["background_image"] = leaf;
        }
        if (opts[RatingsSection]) item.Ratings = ReadRatings(Get(z, key + "ratings.tsv"), plan);
        return item;
    }

    static int SavedCount(Map filters)
    {
        if (filters == null || !filters.ContainsKey("saved")) return 0;
        var saved = filters["saved"] as System.Collections.IList;
        if (saved == null) throw new InvalidDataException(T("profile.invalid"));
        return saved.Count;
    }

    static byte[] ExistingBytes(string path)
    {
        return File.Exists(path) ? File.ReadAllBytes(path) :
            ProtectedData.Unprotect(File.ReadAllBytes(path + ".locked"), null, DataProtectionScope.CurrentUser);
    }

    static void CheckDestination(Profile dest, Incoming item, Transfer plan)
    {
        object value;
        if (item.Settings.TryGetValue("search_filters", out value))
        {
            var filters = value as Map;
            if (filters != null && filters.ContainsKey("saved"))
            {
                string path = Path.Combine(Dir(dest.Id), "settings.json");
                int before = 0;
                if (File.Exists(path) || File.Exists(path + ".locked"))
                {
                    var settings = js.Deserialize<Map>(utf.GetString(ExistingBytes(path)));
                    if (settings.TryGetValue("search_filters", out value)) before = SavedCount(value as Map);
                }
                int after = SavedCount(filters);
                var text = T("profile.filter_count").Replace("#old", before.ToString()).Replace("#new", after.ToString());
                if (before > 0 && after == 0) text += " " + T("profile.filter_clear");
                plan.Replacing(text);
            }
        }
        foreach (var entry in Files)
        {
            var path = Path.Combine(Dir(dest.Id), entry.Value);
            byte[] bytes;
            if (!item.Files.TryGetValue(entry.Value, out bytes)) continue;
            bool open = File.Exists(path);
            if (!open && !File.Exists(path + ".locked")) continue;
            plan.Replacing(labels[entry.Key]);
            if (entry.Key != 8) continue;
            var old = ExistingBytes(path);
            var existing = new ViewTotals();
            existing.Add(js.Deserialize<Map>(utf.GetString(old)), old.Length);
            var replacing = new ViewTotals();
            replacing.Add(js.Deserialize<Map>(utf.GetString(bytes)), bytes.Length);
            plan.Overlaps(existing.Paths, replacing.Paths);
        }
        if (item.Ratings != null)
        {
            plan.Replacing(labels[RatingsSection]);
            var previous = ReadRatings(ExportRatings(dest.Id, new Map()), new Transfer(""));
            plan.Overlaps(previous.Keys, item.Ratings.Keys);
        }
    }

    static bool RestoreProfiles(ZipArchive z, Meta meta, bool[] available, bool[] opts, Profile dest,
        string rules, bool move, Func<string, bool> review, Action<string> report = null)
    {
        if (report == null) report = Warn;
        for (int i = 0; i < opts.Length; i++) opts[i] &= available[i];
        if (dest != null && (Running(dest.Id) || dest.Id == id || meta.Profiles.Count != 1))
        {
            report(T("profile.other"));
            return false;
        }
        Transfer plan;
        try { plan = new Transfer(rules, move ? meta.Known : null, move ? KnownFolders() : null); }
        catch (InvalidDataException) { report(T("profile.bad_rule")); return false; }

        // Validate the entire batch before writing the first profile. Scope collisions
        // to each profile; two profiles may have different views for the same path.
        var incoming = new List<Incoming>();
        long total = 0;
        for (int index = 0; index < meta.Profiles.Count; index++)
        {
            string name = opts[0] ? meta.Profiles[index].Name : T("profile.import");
            if (String.IsNullOrWhiteSpace(name) || name.Length > 36)
                throw new InvalidDataException(T("profile.invalid"));
            var item = Prepare(z, index + "/", opts, plan);
            if (plan.Blocked)
            {
                report(plan.Preview());
                return false;
            }
            total += item.Files.Values.Sum(bytes => (long)bytes.Length);
            CheckArchiveLimits(0, total);
            incoming.Add(item);
        }
        if (dest != null)
        {
            if (dest.RequireDelete && !Verify(dest)) return true;
            CheckDestination(dest, incoming[0], plan);
        }
        string preview = plan.Preview();
        if (dest != null)
            preview = T("profile.replace").Replace("#p", dest.Name)
                + (opts[RatingsSection] ? "\n" + T("profile.replace_ratings") : "") + "\n\n" + preview;
        if (preview.Length > 0 && !review(preview)) return false;
        if (dest != null && Running(dest.Id)) { report(T("profile.other")); return false; }
        for (int index = 0; index < incoming.Count; index++)
        {
            var item = incoming[index];
            var source = meta.Profiles[index];
            var p = dest == null ? new Profile
            {
                Id = Guid.NewGuid().ToString("N")
            }

            : js.Deserialize<Profile>(js.Serialize(dest));
            var name = opts[0] ? source.Name : Program.T("profile.import");
            if (dest == null || opts[0])
            {
                string proposal = name;
                int n = 2;
                while (cat.Items.Any(x => x != dest && x.Name == proposal))
                    proposal = name + " (" + n++ + ")";
                p.Name = proposal;
                if (opts[0])
                {
                    p.Color = source.Color & 0xffffff;
                    p.Icon = source.Icon ?? "";
                    p.Tint = source.Tint;
                    p.Independent = source.Independent;
                    if (opts[5] && !String.IsNullOrEmpty(source.Apps) && !Normal().Any(other => other != dest && other.Apps.Split(';', ',', '、').Intersect(source.Apps.Split(';', ',', '、'), StringComparer.OrdinalIgnoreCase).Any()))
                        p.Apps = source.Apps;
                }
            }

            var input = item.Settings;
            if (input.ContainsKey("background_image"))
                input["background_image"] = Path.Combine(Dir(p.Id), (string)input["background_image"]);
            if (dest != null && p.Auth != 0)
                Seal(p.Id, false);
            try
            {
                var result = dest == null ? Initial() : ReadForArchive(dest.Id);
                if (opts[6] && input.ContainsKey("shortcuts"))
                    p.Independent = true;
                // A pre-merge destination must not resurrect replaced rules on its next startup.
                if (item.Files.ContainsKey(Files[8]))
                    foreach (var field in fields[8].Split(' '))
                        if (field != "remember_folder_views") result.Remove(field);
                CopyFields(input, result, opts, false);
                if (dest == null) NewProfilePolicy(input, result, opts);
                if (opts[7] && input.ContainsKey("background_image"))
                    result["background_image"] = input["background_image"];
                if (dest != null)
                {
                    var backup = Path.Combine(root, "ProfileBackups", Guid.NewGuid().ToString("N"));
                    if (opts[RatingsSection])
                        Atomic(Path.Combine(backup, "ratings.tsv.locked"), ProtectedData.Protect(ExportRatings(p.Id, new Map()), null, DataProtectionScope.CurrentUser));
                    foreach (var file in protectedFiles)
                    {
                        var path = Path.Combine(Dir(p.Id), file);
                        if (File.Exists(path))
                            Atomic(Path.Combine(backup, file + ".locked"), ProtectedData.Protect(File.ReadAllBytes(path), null, DataProtectionScope.CurrentUser));
                    }
                }

                Action writeProfile = () =>
                {
                    foreach (var file in item.Files)
                        Atomic(Path.Combine(Dir(p.Id), file.Key), file.Value);
                    WriteSettings(p.Id, result);
                };
                if (opts[RatingsSection])
                    RestoreRatings(p.Id, item.Ratings, writeProfile);
                else
                    writeProfile();
                if (dest == null)
                    cat.Items.Insert(cat.Items.Count - 1, p);
                else
                    cat.Items[cat.Items.IndexOf(dest)] = p;
                Save();
            }
            finally
            {
                if (p.Auth != 0)
                    Seal(p.Id, true);
            }
        }
        return true;
    }
}
