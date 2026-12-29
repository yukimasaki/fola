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
        "theme dark_shade density accent tint material font font_fallback background_image background_opacity background_anchor background_scale ui_scale sidebar_width sidebar_collapsed sidebar_order hidden_sections sidebar_split preview_pane preview_width default_view default_icon_size sort_by sort_descending show_extensions show_hidden show_thumbnails zip_cover column_order column_widths",
        "pinned favorites favorite_files favorite_names favorite_groups favorite_icons place_names recycle_pinned place_order",
        "",
        "",
        "disabled_plugins title_highlight tab_design multi_row_tabs top_tab_width fit_tab_titles tab_parents tab_parent_width tab_parent_scale tab_parent_smart tab_parent_grow top_ui tab_rows tab_icons tab_progress tab_flow transfer_toast drag_choices tab_mru tab_insert tab_after tab_force tab_close_delay tab_undo show_top_pin remember_top middle_click_foreground tab_layout tab_strip_place hover_enabled hover_name_only hover_list hover_icons hover_photos image_rtl archive_rtl hover_pin_button hover_folders hover_tabs tab_hover_delay_ms hover_delay_ms folder_close_delay_ms hover_inactive hover_order hover_reverse hover_placement pane_grid pane_order pane_reverse tab_minimum file_style thumb_start thumb_images thumb_video thumb_zip thumb_pdf thumb_folders jump_explorer folder_menu_width folder_menu_fit folder_menu_max_width hover_media_width history_limit confirm_organize scrollbar_opacity picker_exclude",
        "shortcuts",
        "",
        "child_sorts folder_hidden remember_folder_views",
        "",
        "history_policy history_tabs recent history_files history_file_times picker_places",
        "",
        "rating_plugin show_rating rating_auto",
        "masking"
    };
    static string[] shared = "shortcuts tab_design tab_layout tab_strip_place top_tab_width multi_row_tabs fit_tab_titles tab_parents tab_parent_width tab_parent_scale tab_parent_smart tab_parent_grow middle_click_foreground scrollbar_opacity double_click_closes_tab one_tab_per_folder single_click point_to_select swipe_nav drag_default drag_choices confirm_recycle double_click_up hover_delay_ms".Split(' ');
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

    static IEnumerable<Map> Tabs(Map data)
    {
        object session, tabs;
        if (data.TryGetValue("session", out session) && session is Map && ((Map)session).TryGetValue("tabs", out tabs) && tabs is System.Collections.IEnumerable)
            return ((System.Collections.IEnumerable)tabs).OfType<Map>();
        return Enumerable.Empty<Map>();
    }

    static bool Pinned(Map tab)
    {
        return tab.ContainsKey("pinned") && true.Equals(tab["pinned"]);
    }

    static void CopyFields(Map from, Map to, bool[] choices, bool exporting)
    {
        for (int i = 1; i < Math.Min(labels.Length, choices.Length); i++)
            if (choices[i])
                foreach (var k in fields[i].Split(' '))
                    if (k != "" && from.ContainsKey(k))
                        to[k] = from[k];
        if (choices[4] || choices[9])
        {
            if (choices[4] && choices[9] && from.ContainsKey("session"))
            {
                to["session"] = from["session"];
                if (from.ContainsKey("desktop_sessions"))
                    to["desktop_sessions"] = from["desktop_sessions"];
                if (from.ContainsKey("session_windows"))
                    to["session_windows"] = from["session_windows"];
            }
            else
            {
                var pins = Tabs(choices[4] ? from : to).Where(Pinned);
                var other = Tabs(choices[9] ? from : to).Where(x => !Pinned(x));
                to["session"] = new
                {
                    tabs = pins.Concat(other).ToArray(),
                    active = 0
                };
                to.Remove("desktop_sessions");
                to.Remove("session_windows");
            }
        }

        if (exporting && !choices[7])
            to.Remove("background_image");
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
            CopyFields(ReadForArchive(source.Id), s, Enumerable.Range(0, 12).Select(i => i < 9).ToArray(), false);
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

    static bool[] Choices(bool importing, out string replacements, out Profile dest, bool[] available, bool all)
    {
        replacements = "";
        dest = null;
        var targets = new[] { T("profile.new") };
        if (importing && !all)
            targets = targets.Concat(Normal().Select(p => T("profile.overwrite").Replace("#p", p.Name))).ToArray();
        var selected = Enumerable.Range(0, labels.Length).Select(i =>
            (available == null || available[i]) && (i < 9 || i == RatingsSection)).ToArray();
        var result = Prompt(importing ? "import" : "export",
            T(importing ? "profile.import_items" : "profile.export_items"),
            T(importing ? "profile.running" : "profile.warning"), "",
            new { labels, targets, selected, available, target = T("profile.target"), remap = T("profile.remap") });
        if (result == null || result.selected == null || result.selected.Length != labels.Length ||
            result.target < 0 || result.target >= targets.Length) return null;
        if (importing)
        {
            replacements = result.text ?? "";
            if (result.target > 0) dest = Normal().ElementAt(result.target - 1);
        }
        return result.selected;
    }

    static void Put(ZipArchive z, string path, byte[] bytes)
    {
        if (bytes.Length > 33554432)
            throw new InvalidDataException(Program.T("profile.limit"));
        using (var stream = z.CreateEntry(path).Open())
            stream.Write(bytes, 0, bytes.Length);
    }

    static byte[] Get(ZipArchive z, string path)
    {
        var e = z.GetEntry(path);
        if (e == null || e.Length > 33554432)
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
    }

    static void Export(Profile one)
    {
        string dummy;
        Profile dest;
        var opts = Choices(false, out dummy, out dest, null, one == null);
        if (opts == null)
            return;
        using (var f = new SaveFileDialog
        {
            Filter = "Flutto " + Program.T("plugins.profiles") + "|*.fluttoprofile",
            FileName = one == null ? "Flutto-backup" : "Flutto-profile"
        }

        )
        {
            if (f.ShowDialog() != DialogResult.OK)
                return;
            var tmp = f.FileName + "." + Guid.NewGuid().ToString("N") + ".tmp";
            try
            {
                using (var z = ZipFile.Open(tmp, ZipArchiveMode.Create))
                {
                    var meta = new Meta
                    {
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
                            if (opts[RatingsSection])
                                Put(z, key + "ratings.tsv", ExportRatings(p.Id, s));
                            if (opts[7] && data.ContainsKey("background_image"))
                            {
                                string path = data["background_image"] as string;
                                if (File.Exists(path) && new FileInfo(path).Length <= 33554432 && ImageType(Path.GetExtension(path)))
                                {
                                    var name = "assets/background" + Path.GetExtension(path).ToLowerInvariant();
                                    Put(z, key + name, File.ReadAllBytes(path));
                                    s["background_image"] = name;
                                }
                                else
                                    s.Remove("background_image");
                            }

                            Put(z, key + "settings.json", utf.GetBytes(js.Serialize(s)));
                            foreach (var entry in Files)
                                if (opts[entry.Key])
                                {
                                    var src = Path.Combine(Dir(p.Id), entry.Value);
                                    if (File.Exists(src))
                                        Put(z, key + entry.Value, File.ReadAllBytes(src));
                                }

                            ok = true;
                        });
                        if (!ok)
                            return;
                    }

                    Put(z, "manifest.json", utf.GetBytes(js.Serialize(meta)));
                }

                if (File.Exists(f.FileName))
                    File.Replace(tmp, f.FileName, null);
                else
                    File.Move(tmp, f.FileName);
            }
            finally
            {
                if (File.Exists(tmp))
                    File.Delete(tmp);
            }
        }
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
    static object Remap(object v, string rules, HashSet<string> missing)
    {
        if (v is Map)
            return ((Map)v).ToDictionary(k => (string)Remap(k.Key, rules, missing), k => Remap(k.Value, rules, missing));
        if (!(v is string) && v is System.Collections.IEnumerable)
            return ((System.Collections.IEnumerable)v).Cast<object>().Select(x => Remap(x, rules, missing)).ToArray();
        var str = v as string;
        if (String.IsNullOrEmpty(str) || !(str.StartsWith(@"\\") || (str.Length >= 3 && str.Substring(1, 2) == @":\")))
            return v;
        str = RemapPath(str, rules);
        if (!str.StartsWith(@"\\") && !Directory.Exists(str) && !File.Exists(str))
            missing.Add(str);
        return str;
    }

    static string RemapPath(string str, string rules)
    {
        if (String.IsNullOrWhiteSpace(rules)) return str;
        foreach (var line in rules.Split('\n'))
        {
            var pair = line.Split(new[] { "=>" }, StringSplitOptions.None);
            if (pair.Length != 2 || pair[0].Trim() == "")
                continue;
            var prefix = pair[0].Trim().TrimEnd('\\');
            if (str.Equals(prefix, StringComparison.OrdinalIgnoreCase) || str.StartsWith(prefix + "\\", StringComparison.OrdinalIgnoreCase))
            {
                str = pair[1].Trim().TrimEnd('\\') + str.Substring(prefix.Length);
                break;
            }
        }

        return str.Length == 2 && str[1] == ':' ? str + "\\" : str;
    }

    static bool[] AvailableSections(Meta meta)
    {
        if (meta == null || meta.Sections == null || meta.Profiles == null ||
            meta.Profiles.Count < 1 || meta.Profiles.Count > 64 ||
            !(meta.Version == 1 && meta.Sections.Length == RatingsSection ||
              meta.Version == 2 && meta.Sections.Length == 13 ||
              meta.Version == 3 && meta.Sections.Length == labels.Length))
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
            if (z.Entries.Count > 512 || z.Entries.Sum(e => e.Length) > 268435456)
                throw new InvalidDataException();
            var meta = js.Deserialize<Meta>(utf.GetString(Get(z, "manifest.json")));
            var available = AvailableSections(meta);
            string rules;
            Profile dest;
            var opts = Choices(true, out rules, out dest, available, meta.Profiles.Count > 1);
            if (opts == null)
                return;
            for (int i = 0; i < opts.Length; i++)
                opts[i] &= available[i];
            if (dest != null && (Running(dest.Id) || dest.Id == id))
            {
                Warn(Program.T("profile.other"));
                return;
            }

            if (dest != null && (!Ask(Program.T("profile.replace").Replace("#p", dest.Name)
                + (opts[RatingsSection] ? "\n\n" + T("profile.replace_ratings") : "")) || (dest.RequireDelete && !Verify(dest))))
                return;
            // Check every selected snapshot before writing even the first profile.
            if (opts[RatingsSection])
                for (int i = 0; i < meta.Profiles.Count; i++)
                    ReadRatings(Get(z, i + "/ratings.tsv"), rules);
            for (int index = 0; index < meta.Profiles.Count; index++)
            {
                var key = index + "/";
                var source = meta.Profiles[index];
                var p = dest == null ? new Profile
                {
                    Id = Guid.NewGuid().ToString("N")
                }

                : js.Deserialize<Profile>(js.Serialize(dest));
                var name = opts[0] ? source.Name : Program.T("profile.import");
                if (dest == null || opts[0])
                {
                    if (String.IsNullOrWhiteSpace(name) || name.Length > 36)
                        throw new InvalidDataException();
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

                var missing = new HashSet<string>();
                var input = (Map)Remap(js.Deserialize<Map>(utf.GetString(Get(z, key + "settings.json"))), rules, missing);
                var files = new Dictionary<string, byte[]>();
                foreach (var entry in Files)
                    if (opts[entry.Key] && z.GetEntry(key + entry.Value) != null)
                    {
                        var value = js.DeserializeObject(utf.GetString(Get(z, key + entry.Value)));
                        files[entry.Value] = utf.GetBytes(js.Serialize(Remap(value, rules, missing)));
                    }

                var bg = input.ContainsKey("background_image") ? input["background_image"] as string : null;
                input.Remove("background_image");
                if (opts[7] && bg != null && bg == "assets/background" + Path.GetExtension(bg) && ImageType(Path.GetExtension(bg)))
                {
                    var leaf = "background-" + Guid.NewGuid().ToString("N") + Path.GetExtension(bg);
                    files[leaf] = Get(z, key + bg);
                    input["background_image"] = Path.Combine(Dir(p.Id), leaf);
                }

                if (missing.Count > 0 && !Ask(Program.T("profile.missing").Replace("#n", missing.Count.ToString()) + "\n" + String.Join("\n", missing.Take(6))))
                    return;
                if (dest != null && p.Auth != 0)
                    Seal(p.Id, false);
                try
                {
                    var result = dest == null ? Initial() : ReadForArchive(dest.Id);
                    if (opts[6] && input.ContainsKey("shortcuts"))
                        p.Independent = true;
                    CopyFields(input, result, opts, false);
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
                        foreach (var file in files)
                            Atomic(Path.Combine(Dir(p.Id), file.Key), file.Value);
                        WriteSettings(p.Id, result);
                    };
                    if (opts[RatingsSection])
                        RestoreRatings(p.Id, ReadRatings(Get(z, key + "ratings.tsv"), rules), writeProfile);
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
        }
    }
}
