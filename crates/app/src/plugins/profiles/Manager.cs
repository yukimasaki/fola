using System;
using System.IO;
using System.Drawing;
using System.Linq;
using System.Windows.Forms;
using System.Diagnostics;
using System.Text.RegularExpressions;
using System.Collections.Generic;
using System.Security.Cryptography;
using Map = System.Collections.Generic.Dictionary<string, object>;

static partial class Program
{
    static string Input(string title, string label, string value, bool secret = false)
    {
        var answer = Prompt(secret ? "secret" : "name", title, label, value);
        return answer == null ? null : answer.text;
    }

    static IEnumerable<Profile> Normal()
    {
        return cat.Items.Where(p => p.Id != "guest");
    }

    static void Lock()
    {
        RevokeResume(id);
        if (Stop(id))
            Application.Exit();
    }

    static bool Unique(string name, Profile except)
    {
        if (name.Length < 1 || name.Length > 36 || cat.Items.Any(p => p != except && String.Equals(p.Name, name, StringComparison.OrdinalIgnoreCase)))
        {
            Warn(Program.T("profile.unique"));
            return false;
        }

        return true;
    }

    // Keep the verified edit in this process, under the existing profile mutex.
    // Closing the editor closes its anonymous pipe and abandons the transaction.
    sealed class Change
    {
        public Profile Data = null;
        public string Secret = "", Repeat = "";
        public bool Presentation = false, MaskUser = true;
        public string Folder = "";
    }

    static int UpdateProfile(Profile original, StreamReader reader, StreamWriter writer)
    {
        if (original != null && !Verify(original))
            return 2;
        writer.WriteLine("ready");
        for (;;)
        {
            var line = reader.ReadLine();
            if (line == null)
                return 2;
            var edit = js.Deserialize<Change>(line);
            var p = edit.Data;
            p.Name = p.Name.Trim();
            p.Icon = p.Icon.Trim();
            p.Apps = p.Apps.Trim();
            string error = ValidateEdit(original, edit);
            if (error != null)
            {
                writer.WriteLine(error);
                continue;
            }
            p.Id = original == null ? Guid.NewGuid().ToString("N") : original.Id;
            p.Salt = p.Hash = "";
            if (p.Auth == 1 || p.Auth == 2)
            {
                if (edit.Secret == "")
                {
                    p.Salt = original.Salt;
                    p.Hash = original.Hash;
                }
                else
                {
                    byte[] salt = new byte[16];
                    using (var rng = RandomNumberGenerator.Create())
                        rng.GetBytes(salt);
                    p.Salt = Convert.ToBase64String(salt);
                    p.Hash = Convert.ToBase64String(Key(edit.Secret, p.Salt));
                }
            }
            // Existing Hello protection was already verified when opening this editor.
            else if (p.Auth == 3 && (original == null || original.Auth != 3))
            {
                TraceAuth(p, "EnableHello");
                if (!VerifyHello(p))
                {
                    writer.WriteLine(Program.T("profile.hello_error"));
                    continue;
                }
            }
            if (original == null)
            {
                Directory.CreateDirectory(Dir(p.Id));
                var settings = Initial();
                if (edit.Presentation)
                {
                    p.Independent = true;
                    ConfigurePresentation(settings, edit.Folder.Trim(), edit.MaskUser);
                }
                WriteSettings(p.Id, settings);
                cat.Items.Insert(cat.Items.Count - 1, p);
            }
            else
                cat.Items[cat.Items.IndexOf(original)] = p;
            if (id == p.Id)
                current = p;
            if (original != null)
                RevokeResume(p.Id);
            Save();
            if (p.Id == id)
                RememberResume(p);
            if (original != null && original.Auth == 0 && p.Auth != 0)
            {
                // The owner can be a different resident from the profile editor.
                if (Running(p.Id))
                    StartProtection(p.Id, int.Parse(File.ReadAllText(Live(p.Id))));
                else
                    Seal(p.Id, true);
            }
            else if (id != p.Id && !Running(p.Id))
                Seal(p.Id, p.Auth != 0);
            writer.WriteLine("saved");
            return 0;
        }
    }

    static void ConfigurePresentation(Map settings, string folder, bool maskUser)
    {
        foreach (var key in shared)
            settings.Remove(key);
        settings["favorites"] = folder == "" ? new string[0] : new[] { folder };
        settings["quick_access_seen"] = new string[0];
        settings["home_hidden"] = new[] { "drives", "network" };
        settings["hidden_sections"] = new[] { "network" };
        settings["collapsed_sections"] = new[] { "this_pc" };
        foreach (var key in new[] { "remember_folders", "remember_commands", "search_history",
            "home_recent_files", "global_search", "hover_inactive", "hover_sidebar",
            "transfer_toast", "show_hidden", "sidebar_follow" })
            settings[key] = false;
        settings["history_policy"] = new { files = false, tabs = false, windows = 0, generations = 0 };
        settings["show_extensions"] = settings["hover_enabled"] = settings["tab_progress"] = settings["tab_flow"] = true;
        settings["start_location"] = folder == "" ? "home_page" : "folder";
        if (folder != "")
            settings["start_folder"] = folder;
        settings["masking"] = new { enabled = true, username = maskUser, startup_checked = true };
    }

    // Initial() supplies the default. Inheritance must not undo a profile's own choice.
    static void PreserveStartup(Map s, bool independent)
    {
        object location, value;
        if (!s.TryGetValue("start_location", out location))
            s["start_location"] = "last_session";
        if (!independent || !s.TryGetValue("masking", out value)) return;
        var masking = value as Map;
        if (masking == null || masking.ContainsKey("startup_checked")) return;
        masking["startup_checked"] = true;
        // Older helpers overwrote the template on every launch. Repair its distinct
        // history policy once, leaving a later explicit last-session choice intact.
        if (!Equals(location, "last_session") || !masking.TryGetValue("enabled", out value)
            || !true.Equals(value) || !s.TryGetValue("history_policy", out value)) return;
        var policy = value as Map;
        if (policy == null || !new[] { "files", "tabs" }.All(k => policy.ContainsKey(k) && false.Equals(policy[k]))
            || !new[] { "windows", "generations" }.All(k => policy.ContainsKey(k) && 0.Equals(policy[k]))) return;
        s["start_location"] = s.TryGetValue("start_folder", out value)
            && !String.IsNullOrWhiteSpace(value as string) ? "folder" : "home_page";
    }

    static string AppKey(string s)
    {
        s = s.Trim();
        return s.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ? s.Substring(0, s.Length - 4) : s;
    }

    static string ValidateEdit(Profile original, Change edit)
    {
        var p = edit.Data;
        if (original == null && edit.Presentation && !String.IsNullOrWhiteSpace(edit.Folder)
            && (!Path.IsPathRooted(edit.Folder.Trim()) || !Directory.Exists(edit.Folder.Trim())))
            return Program.T("profile.folder_error");
        if (p.Name.Length < 1 || p.Name.Length > 36 || cat.Items.Any(o => o != original && String.Equals(o.Name, p.Name, StringComparison.OrdinalIgnoreCase)))
            return Program.T("profile.unique");
        if (p.Icon.Length > 4 || p.Color < 0 || p.Color > 0xffffff || p.Idle < 0 || p.Idle > 1440 || p.Auth < 0 || p.Auth > 3)
            return Program.T("profile.invalid_fields");
        var used = new HashSet<string>(Normal().Where(o => o != original).SelectMany(o => o.Apps.Split(';', ',', '、')).Select(AppKey), StringComparer.OrdinalIgnoreCase);
        if (p.Apps.Split(';', ',', '、').Select(AppKey).Any(a => a != "" && used.Contains(a)))
            return Program.T("profile.app_error");
        if ((p.Auth == 1 || p.Auth == 2) && (original == null || p.Auth != original.Auth || edit.Secret != "" || edit.Repeat != ""))
            if (edit.Secret != edit.Repeat || (p.Auth == 1 ? !Regex.IsMatch(edit.Secret, @"^[0-9]{6,32}\z") : edit.Secret.Length < 8))
                return Program.T("profile.secret_error");
        return null;
    }

    static void Shortcut(Profile p)
    {
        if (!Verify(p))
            return;
        using (var f = new SaveFileDialog
        {
            Title = Program.T("profile.shortcut"),
            InitialDirectory = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
            FileName = "Flutto - " + String.Concat(p.Name.Split(Path.GetInvalidFileNameChars())) + ".lnk",
            Filter = Program.T("profile.shortcut_file") + "|*.lnk"
        }

        )
        {
            if (f.ShowDialog() != DialogResult.OK)
                return;
            dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
            dynamic link = shell.CreateShortcut(f.FileName);
            link.TargetPath = exe;
            link.Arguments = "--profile=" + p.Id;
            link.IconLocation = exe + ",0";
            link.Save();
        }
    }

    sealed class Request
    {
        public string Action = "", Id = "";
        public int Display = -1;
        public string Archive = null;
    }

    static int RunAction()
    {
        using (var reader = new StreamReader(Console.OpenStandardInput(), utf))
        using (var writer = new StreamWriter(Console.OpenStandardOutput(), utf) { AutoFlush = true })
        {
            // The streams above own the editor conversation. Clearing HANDLE_FLAG_INHERIT
            // alone can leave stale standard handle values in a child GUI process.
            // Its next CreateProcess (e.g. profile inheritance) then fails with error 6.
            if (!SetStdHandle(-10, IntPtr.Zero) || !SetStdHandle(-11, IntPtr.Zero))
                throw new System.ComponentModel.Win32Exception();
            var r = js.Deserialize<Request>(reader.ReadLine());
            switch (r.Action)
            {
                case "add": return UpdateProfile(null, reader, writer);
                case "guest": Open(cat.Items.Single(x => x.Id == "guest"), false); return 0;
                case "lock": if (current.Auth != 0) Lock(); return 0;
                case "import": Import(r.Archive); return 0;
                case "backup": Export(null); return 0;
                case "display":
                    if (r.Display < 0 || r.Display > 3) return 1;
                    cat.Display = r.Display;
                    Save();
                    return 0;
            }
            var p = Normal().SingleOrDefault(x => x.Id == r.Id);
            if (p == null) return 1;
            switch (r.Action)
            {
                case "edit": return UpdateProfile(p, reader, writer);
                case "switch": return Open(p, false);
                case "switch-window": return Open(p, false, true);
                case "separate": Open(p, true); break;
                case "default":
                    if (!Verify(cat.Items.First(x => x.Id == cat.Default)) || (p.Id != cat.Default && !Verify(p)))
                        return 2;
                    cat.Default = p.Id;
                    Save();
                    break;
                case "shortcut": Shortcut(p); break;
                case "export": Export(p); break;
                case "duplicate": Duplicate(p); break;
                case "delete":
                    if (p.Id == "main" || p.Id == id || p.Id == cat.Default || Running(p.Id))
                    {
                        Warn(Program.T("profile.no_delete"));
                        return 2;
                    }
                    if ((p.RequireDelete && !Verify(p)) || !Ask(Program.T("profile.confirm_delete").Replace("#p", p.Name)))
                        return 2;
                    var dir = Dir(p.Id);
                    if (Directory.Exists(dir))
                        Directory.Move(dir, dir + ".removed-" + DateTime.UtcNow.Ticks);
                    cat.Items.Remove(p);
                    Save();
                    break;
                default: return 1;
            }
            return 0;
        }
    }
}
