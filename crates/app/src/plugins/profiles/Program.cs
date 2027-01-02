using System;
using System.Collections.Generic;
using System.Drawing;
using System.Linq;
using System.IO;
using System.Diagnostics;
using System.Security.Cryptography;
using System.Windows.Forms;
using System.Runtime.InteropServices;
using System.Text;
using System.Web.Script.Serialization;
using Microsoft.Win32;
using Map = System.Collections.Generic.Dictionary<string, object>;

public class Profile
{
    public string Id = "main", Name = Program.T("profile.main"), Icon = "", Apps = "", Salt = "", Hash = "";
    public int Color = 0x367ad8, Auth = 0, Idle = 0;
    public bool RequireStartup = true;
    public bool Tint = false, RequireCopy = true, RequireExport = true, RequireDelete = true, RequireReveal = false, RequireHidden = false, Independent = false, LockWindows = true, LockSwitch = true;
    public override string ToString()
    {
        return Name;
    }
}

public class Catalog
{
    public string Default = "main";
    public int Display = 0;
    public List<Profile> Items = new List<Profile>();
}

static partial class Program
{
    // Same build-time catalog as the GPUI settings page, including before unlock.
    static class CatalogStrings
    {
        internal static readonly System.Collections.Generic.Dictionary<string, string> Values =
            new System.Collections.Generic.Dictionary<string, string>();
        static CatalogStrings()
        {
            var locale = Environment.GetEnvironmentVariable("FLUTTO_PROFILE_LANG") ?? "en";
            using (var input = new StreamReader(typeof(Program).Assembly.GetManifestResourceStream("profiles.tsv"), Encoding.UTF8))
            {
                string line;
                while ((line = input.ReadLine()) != null)
                {
                    var row = line.Split('\t');
                    if (row[0] == locale || (row[0] == "en" && !Values.ContainsKey(row[1])))
                        Values[row[1]] = row[2];
                }
            }
        }
    }

    internal static string T(string key) { return CatalogStrings.Values[key]; }

    static string root, exe, id, db;
    static int pid;
    static Catalog cat;
    static Profile current;
    static JavaScriptSerializer js = new JavaScriptSerializer
    {
        MaxJsonLength = 33554432,
        RecursionLimit = 80
    };
    static Encoding utf = new UTF8Encoding(false, true);
    static string Dir(string key)
    {
        Guid g;
        if (key == "main")
            return root;
        if (key != "guest" && !Guid.TryParseExact(key, "N", out g))
            throw new InvalidDataException(Program.T("profile.bad_id"));
        return Path.Combine(root, "Profiles", key);
    }

    static string Live(string key)
    {
        return Path.Combine(root, "live-" + key);
    }

    // Positive, local-only state. Neither settings backup nor an old last-window
    // preference by itself authorizes a resume. No PIN or secret is stored here.
    static string ResumePath(string key)
    {
        return Path.Combine(Dir(key), ".profile-resume");
    }

    static void RevokeResume(string key)
    {
        var path = ResumePath(key);
        for (int attempt = 1; ; attempt++)
        {
            try { File.Delete(path); return; }
            catch (DirectoryNotFoundException) { return; }
            catch (IOException)
            {
                if (attempt >= 5) throw;
                System.Threading.Thread.Sleep(20 * attempt);
            }
        }
    }

    static void RememberResume(Profile p)
    {
        if (p.Auth == 0 || p.RequireStartup || p.Id == "guest")
            return;
        try { Atomic(ResumePath(p.Id), utf.GetBytes(p.Id)); }
        catch (Exception e) { Diagnostic(e, 0); }
    }

    static bool CanResume()
    {
        if (current.RequireStartup || current.Auth == 0 || id == "guest")
            return false;
        try
        {
            foreach (var path in new[] { Path.Combine(root, "last-window-profile"), ResumePath(id) })
                using (var input = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read | FileShare.Delete))
                using (var reader = new StreamReader(input, utf))
                    if (input.Length > 128 || reader.ReadToEnd() != id)
                        return false;
            if (current.Idle > 0)
            {
                var info = new LastInput { size = 8 };
                if (!GetLastInputInfo(ref info) ||
                    unchecked((uint)Environment.TickCount - info.time) >= current.Idle * 60000u)
                    return false;
            }
            return true;
        }
        catch (IOException) { return false; }
        catch (UnauthorizedAccessException) { return false; }
    }

    static bool Running(string key)
    {
        try
        {
            int num = int.Parse(File.ReadAllText(Live(key)));
            using (var proc = Process.GetProcessById(num))
                return !proc.HasExited && String.Equals(proc.MainModule.FileName, exe, StringComparison.OrdinalIgnoreCase);
        }
        catch
        {
            return false;
        }
    }

    // Never include paths, profile names, exception text or request data.
    static void Diagnostic(Exception e, int attempt)
    {
        try
        {
            if (root == null) return;
            var log = Path.Combine(root, "profile-errors.log");
            if (File.Exists(log) && new FileInfo(log).Length > 262144) return;
            File.AppendAllText(log, String.Format("{0:O} operation={1} attempt={2} {3} 0x{4:X8}\r\n",
                DateTimeOffset.Now, authMode == "inherit" ? "inherit" : authMode == "watch" ? "watch" : "profile",
                attempt, e.GetType().Name, e.HResult));
        }
        catch (Exception) { }
    }

    // Stable across CLR processes. Separate from the manager mutex: a switch can
    // launch the target while the source is still waiting inside RunAction.
    static void Inherit()
    {
        string key;
        using (var sha = SHA256.Create())
            key = BitConverter.ToString(sha.ComputeHash(utf.GetBytes(Path.GetFullPath(Dir(id)).ToUpperInvariant())));
        using (var gate = new System.Threading.Mutex(false, @"Local\Flutto.Inherit." + key))
        {
            try { if (!gate.WaitOne(5000)) throw new TimeoutException(); }
            catch (System.Threading.AbandonedMutexException) { }
            try
            {
                for (int attempt = 1; ; attempt++)
                {
                    try
                    {
                        Load();
                        ApplyInheritance();
                        return;
                    }
                    catch (IOException e)
                    {
                        int code = e.HResult & 65535;
                        // ERROR_UNABLE_TO_MOVE_REPLACEMENT_2 may have moved the
                        // original. Never reconstruct missing settings from defaults.
                        if (attempt >= 5 || !(code == 32 || code == 33 || code == 80 || code == 183 || code == 1175 || code == 1176))
                            throw;
                        Diagnostic(e, attempt);
                        System.Threading.Thread.Sleep(30 << (attempt - 1));
                    }
                }
            }
            finally { gate.ReleaseMutex(); }
        }
    }

    static void ApplyInheritance()
    {
        // A second switch may have sealed the target since authentication.
        if (File.Exists(Path.Combine(Dir(id), "settings.json.locked")))
            throw new InvalidDataException(T("profile.conflict"));
        var s = ReadSettings(id);
        string before = js.Serialize(s);
        var file = Path.Combine(root, "shared.json");
        var common = File.Exists(Path.Combine(root, "settings.json")) ? ReadSettings("main") : File.Exists(file) ? js.Deserialize<Map>(File.ReadAllText(file)) : new Map();
        foreach (var k in shared)
            if (!current.Independent && common.ContainsKey(k))
                s[k] = common[k];
        foreach (var k in new[]
        {
            "open_folders_in_arke",
            "win_e_opens_arke",
            "autoplay_drives",
            "autoplay_phones",
            "autoplay_tabs",
            "autostart",
            "start_menu"
        })
            if (common.ContainsKey(k))
                s[k] = common[k];
        PreserveStartup(s, current.Independent);
        if (before != js.Serialize(s))
            WriteSettings(id, s);
    }

    static void Atomic(string path, byte[] data)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(path));
        var tmp = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
        File.WriteAllBytes(tmp, data);
        try
        {
            if (File.Exists(path))
                File.Replace(tmp, path, null);
            else
                File.Move(tmp, path);
        }
        finally
        {
            if (File.Exists(tmp))
                File.Delete(tmp);
        }
    }

    static void Json(string path, object data)
    {
        Atomic(path, utf.GetBytes(js.Serialize(data)));
    }

    static void Load()
    {
        cat = File.Exists(db) ? js.Deserialize<Catalog>(File.ReadAllText(db)) : new Catalog
        {
            Items =
            {
                new Profile(),
                new Profile
                {
                    Id = "guest",
                    Name = Program.T("profile.guest"),
                    Color = 0x8b98a4
                }
            }
        };
        foreach (var p in cat.Items)
            Dir(p.Id);
        current = cat.Items.Single(p => p.Id == id);
    }

    static void Save()
    {
        Json(db, cat);
    }

    static void Warn(string msg)
    {
        if (authMode != "watch" && authMode != "inherit")
            Prompt("warning", T("plugins.profiles"), msg);
    }

    static bool Ask(string msg)
    {
        return Prompt("confirm", T("plugins.profiles"), msg) != null;
    }

    static byte[] Key(string secret, string salt)
    {
        using (var k = new Rfc2898DeriveBytes(secret, Convert.FromBase64String(salt), 600000, HashAlgorithmName.SHA256))
            return k.GetBytes(32);
    }

    [DllImport("user32.dll")]
    static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int process);

    static bool VerifyHello(Profile p)
    {
        // Anchor consent to the actual editor, even though this process is a helper.
        var hwnd = GetForegroundWindow();
        int process;
        if (hwnd != IntPtr.Zero && GetWindowThreadProcessId(hwnd, out process) != 0 && process == pid)
            return Hello.Verify(hwnd);
        // Before the first Flutto window, use a real themed owner for consent.
        return Prompt("hello", "Windows Hello", T("profile.verify").Replace("#p", p.Name)) != null;
    }

    static string authMode;

    static void TraceAuth(Profile p, string reason)
    {
        // No names, paths, input or credentials. Diagnostics must never block authentication.
        try
        {
            var file = Path.Combine(root, "profile-auth.log");
            if (File.Exists(file) && new FileInfo(file).Length > 65536)
                File.Delete(file);
            File.AppendAllText(file, String.Format("{0:O} caller={1} pid={2} reason={3} method={4} target={5}\r\n",
                DateTimeOffset.Now, authMode, pid, reason, p.Auth, p.Id == id ? "current" : "other"));
        }
        catch (Exception) { }
    }

    static bool Verify(Profile p, [System.Runtime.CompilerServices.CallerMemberName] string reason = "")
    {
        if (p.Auth == 0)
            return true;
        TraceAuth(p, reason);
        if (p.Auth == 3)
            return VerifyHello(p);

        var pass = Input(Program.T("profile.unlock").Replace("#p", p.Name), p.Auth == 1 ? "PIN" : Program.T("profile.password"), "", true);
        if (pass == null)
            return false;
        var a = Key(pass, p.Salt);
        var b = Convert.FromBase64String(p.Hash);
        int diff = a.Length ^ b.Length;
        for (int i = 0; i < Math.Min(a.Length, b.Length); i++)
            diff |= a[i] ^ b[i];
        if (diff == 0)
            return true;
        System.Threading.Thread.Sleep(800);
        Warn(Program.T("profile.failed"));
        return false;
    }

    static Process Launch(string key, string flags, bool switching = false)
    {
        Dir(key);
        var info = new ProcessStartInfo(exe, "--profile=" + key + " " + flags) { UseShellExecute = false };
        info.EnvironmentVariables.Remove("FLUTTO_SWITCH_TARGET");
        if (switching) info.EnvironmentVariables["FLUTTO_SWITCH_TARGET"] = key;
        return Process.Start(info);
    }

    static bool Stop(string key)
    {
        if (!Running(key))
            return true;
        using (var q = Launch(key, "--quit"))
            q.WaitForExit(12500);
        // A plain profile has no helper to remove its PID on exit.
        bool cleanup = key == "guest" || cat.Items.Single(p => p.Id == key).Auth != 0;
        for (int i = 0; i < 65 && (cleanup ? File.Exists(Live(key)) : Running(key)); i++)
            System.Threading.Thread.Sleep(80);
        if (cleanup ? File.Exists(Live(key)) : Running(key))
        {
            Warn(Program.T("profile.finish"));
            return false;
        }

        return true;
    }

    static int Open(Profile target, bool separate, bool oneWindow = false)
    {
        if (target.Id == id && !separate)
            return 2;
        bool guest = target.Id == "guest";
        if (guest)
        {
            if (cat.Items.First(x => x.Id == "main").Auth == 0)
            {
                Warn(Program.T("profile.setup_guest"));
                return 2;
            }

            if (!Ask(Program.T("profile.start_guest")))
                return 2;
            foreach (var p in cat.Items.Where(x => x.Id != "guest"))
                RevokeResume(p.Id);
            foreach (var p in cat.Items.Where(x => x.Id != "guest"))
                if (!Stop(p.Id))
                    return 2;
            ClearGuest();
            Atomic(Path.Combine(Dir("guest"), ".flutto-guest"), new byte[0]);
            if (!String.Equals(Path.GetFullPath(Path.Combine(Path.GetDirectoryName(exe), "data")), root, StringComparison.OrdinalIgnoreCase))
                Atomic(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Flutto", "Profiles", "guest", ".flutto-guest"), new byte[0]);
            Json(Path.Combine(Dir("guest"), "settings.json"), new { favorites = new string[0], pinned = new string[0], quick_access_seen = new string[0], keep_running = false, remember_folders = false, remember_commands = false, search_history = false, home_recent_files = false, onboarding_done = true, onboarding_offered = true, start_menu_offered = true, start_location = "home_page" });
            Atomic(Path.Combine(root, "guest.start"), utf.GetBytes("start"));
        }

        // Switching is never a resume, even if the last-window write is delayed.
        if (target.Id != id && target.Auth != 0 && !target.RequireStartup)
            RevokeResume(target.Id);
        var already = Running(target.Id);
        var reuse = already && !separate && !guest && id != "guest";
        var proc = Launch(target.Id, separate || reuse ? "--new-window" : "", reuse);
        if (!separate && !guest && id != "guest")
        {
            if (already)
            {
                proc.WaitForExit();
                if (proc.ExitCode != 0)
                    return 2;
            }
            else
                while (!proc.WaitForExit(125) && !Running(target.Id))
                {
                }

            if (!Running(target.Id))
                return 2;
            // Preserve guest isolation and authenticated lock-on-switch.
            if (oneWindow && current.Auth == 0)
                return 3;
            if (current.Auth != 0 && current.LockSwitch && !current.RequireStartup)
                RevokeResume(id);
            if ((current.Auth == 0 || current.LockSwitch) && !Stop(id))
                return 2;
        }

        Application.Exit();
        return 0;
    }

    static void ClearGuest()
    {
        var dirs = new List<string>
        {
            Dir("guest")
        };
        if (!String.Equals(Path.GetFullPath(Path.Combine(Path.GetDirectoryName(exe), "data")), root, StringComparison.OrdinalIgnoreCase))
            dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Flutto", "Profiles", "guest"));
        foreach (var dir in dirs)
        {
            if (!Directory.Exists(dir))
                continue;
            if (!File.Exists(Path.Combine(dir, ".flutto-guest")) || (File.GetAttributes(dir) & FileAttributes.ReparsePoint) != 0)
                throw new IOException(Program.T("profile.guest_error"));
            Directory.Delete(dir, true);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    struct LastInput
    {
        public uint size, time;
    }

    [DllImport("user32.dll")]
    static extern bool GetLastInputInfo(ref LastInput info);
    // A quit or a silent uninstall can finish while the CLR is still starting.
    // Hold a handle once acquired so the check and wait refer to the same process.
    static Process WatchParent()
    {
        Process parent = null;
        try
        {
            parent = Process.GetProcessById(pid);
            if (!parent.HasExited && String.Equals(parent.MainModule.FileName, exe, StringComparison.OrdinalIgnoreCase))
                return parent;
        }
        catch (ArgumentException) { } // No such PID.
        catch (InvalidOperationException) { } // Exited during lookup.
        catch (System.ComponentModel.Win32Exception)
        {
            if (parent == null || !parent.HasExited)
                throw;
        }
        if (parent != null)
            parent.Dispose();
        return null;
    }

    static void StartProtection(string key, int owner)
    {
        var args = "watch \"" + root + "\" \"" + exe + "\" " + key + " " + owner;
        Process.Start(new ProcessStartInfo(Application.ExecutablePath, args) { UseShellExecute = false }).Dispose();
    }

    static void Watch()
    {
        // A quick remove/re-enable can overlap the previous watch's last tick.
        using (var gate = new System.Threading.Mutex(false, @"Local\Flutto.ProfileWatch." + pid))
        {
            try { if (!gate.WaitOne(2000)) return; }
            catch (System.Threading.AbandonedMutexException) { }
            try { WatchSession(); }
            finally { gate.ReleaseMutex(); }
        }
    }

    static bool OwnsRegistration()
    {
        try { return File.ReadAllText(Live(id)) == pid.ToString(); }
        catch (FileNotFoundException) { return false; }
    }

    static void WatchSession()
    {
        using (var parent = WatchParent())
        {
            if (parent == null)
            {
                // The owner may have quit during a live upgrade to PIN/password.
                if (current.Auth != 0 && OwnsRegistration())
                {
                    Seal(id, true);
                    File.Delete(Live(id));
                }
                return;
            }
            Atomic(Live(id), utf.GetBytes(pid.ToString()));
            if (id == "guest")
                File.Delete(Path.Combine(root, "guest.start"));
            bool locking = false;
            Action close = delegate
            {
                if (locking)
                    return;
                locking = true;
                try
                {
                    try { RevokeResume(id); }
                    catch (Exception e)
                    {
                        Diagnostic(e, 1);
                        // Do not leave a stale resume grant when a reader denies deletion.
                        Atomic(Path.Combine(root, "last-window-profile"), new byte[0]);
                    }
                    if (!parent.HasExited)
                        using (var q = Launch(id, "--quit"))
                            q.WaitForExit(11500);
                }
                finally
                {
                    locking = false;
                }
            };
            SessionSwitchEventHandler handler = (s, e) =>
            {
                if (e.Reason == SessionSwitchReason.SessionLock && current.Auth != 0 && current.LockWindows)
                    close();
            };
            SystemEvents.SessionSwitch += handler;
            while (!parent.WaitForExit(1000))
            {
                try
                {
                    Load();
                }
                catch
                {
                    continue;
                }

                if (id != "guest" && current.Auth == 0)
                {
                    SystemEvents.SessionSwitch -= handler;
                    return;
                }
                var info = new LastInput
                {
                    size = 8
                };
                if (current.Auth != 0 && current.Idle > 0 && GetLastInputInfo(ref info) && unchecked((uint)Environment.TickCount - info.time) >= current.Idle * 60000u)
                    close();
            }

            SystemEvents.SessionSwitch -= handler;
            if (OwnsRegistration())
            {
                try
                {
                    Load();
                    if (id == "guest")
                        ClearGuest();
                    else if (current.Auth != 0)
                        Seal(id, true);
                }
                finally
                {
                    File.Delete(Live(id));
                }
            }
        }
    }

    static string[] protectedFiles =
    {
        "settings.json",
        "session.json",
        "tags.jsonl",
        "folder_views.json",
        "settings-before-folder-merge.json",
        "views-before-folder-merge.json",
        "workspaces.json",
        "tab-history.json",
        "search_history.json",
        "shelf.json"
    };
    static void Seal(string key, bool close)
    {
        foreach (string name in protectedFiles)
        {
            var path = Path.Combine(Dir(key), name);
            var vault = path + ".locked";
            if (close && File.Exists(path))
            {
                if (key == "main" && name == "settings.json")
                {
                    var data = ReadSettings("main");
                    var config = new Map();
                    foreach (var k in shared.Concat(new[] { "open_folders_in_arke", "win_e_opens_arke", "autoplay_drives", "autoplay_phones", "autoplay_tabs", "autostart", "start_menu" }))
                        if (data.ContainsKey(k))
                            config[k] = data[k];
                    Json(Path.Combine(root, "shared.json"), config);
                }

                Atomic(vault, ProtectedData.Protect(File.ReadAllBytes(path), null, DataProtectionScope.CurrentUser));
                File.Delete(path);
            }
            else if (!close && File.Exists(vault))
            {
                if (File.Exists(path))
                    throw new IOException(Program.T("profile.conflict"));
                Atomic(path, ProtectedData.Unprotect(File.ReadAllBytes(vault), null, DataProtectionScope.CurrentUser));
                File.Delete(vault);
            }
        }
    }

    static void EditData(Profile p, bool authenticate, Action act)
    {
        if (authenticate && !Verify(p))
            return;
        var closed = !Running(p.Id) && p.Auth != 0;
        if (closed)
            Seal(p.Id, false);
        try
        {
            act();
        }
        finally
        {
            if (closed && !Running(p.Id))
                Seal(p.Id, true);
        }
    }

    [DllImport("kernel32.dll")]
    static extern IntPtr GetStdHandle(int id);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetStdHandle(int id, IntPtr handle);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetHandleInformation(IntPtr handle, uint mask, uint flags);

    [STAThread]
    static int Main(string[] args)
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        try
        {
            // The watcher and launched applications must never inherit the editor pipes.
            if (args[0] == "ui" && (!SetHandleInformation(GetStdHandle(-10), 1, 0)
                || !SetHandleInformation(GetStdHandle(-11), 1, 0)))
                return 1;
            authMode = args[0];
            root = Path.GetFullPath(args[1]);
            exe = Path.GetFullPath(args[2]);
            id = args[3];
            pid = int.Parse(args[4]);
            db = Path.Combine(root, "profiles.json");
            if (authMode != "inherit") Load();
            switch (args[0])
            {
                case "error":
                    Warn(Program.T("profile.load"));
                    return 1;
                case "visibility": return current != null && Verify(current) ? 0 : 1;
                case "auth":
                    bool resume = args.Length == 6 && args[5] == "resume" && CanResume();
                    if (!resume && !Verify(current))
                        return 1;
                    if (!Running(id))
                        Seal(id, false);
                    if (!resume)
                        RememberResume(current);
                    return 0;
                case "owner":
                    if (!Verify(cat.Items.First(p => p.Id == "main")))
                        return 1;
                    if (!Stop("guest"))
                        return 1;
                    if (id == "main")
                        Seal(id, false);
                    return 0;
                case "inherit":
                    Inherit();
                    return 0;
                case "watch":
                    Watch();
                    return 0;
            }

            using (var m = new System.Threading.Mutex(false, @"Local\Flutto.ProfileManager." + Path.GetFullPath(root).ToLowerInvariant().GetHashCode()))
            {
                try
                {
                    if (!m.WaitOne(0))
                        return 1;
                }
                catch (System.Threading.AbandonedMutexException)
                {
                }

                if (!Process.GetProcessesByName(Path.GetFileNameWithoutExtension(exe)).Any(p => p.Id == pid))
                    return 1;
                // Another manager may have saved between startup and acquiring the mutex.
                Load();
                if (!File.Exists(db))
                {
                    Save();
                    Atomic(Live(id), utf.GetBytes(pid.ToString()));
                }

                var lifetime = new Timer
                {
                    Interval = 600
                };
                lifetime.Tick += (s, e) =>
                {
                    if (!Running(id) && !Process.GetProcessesByName(Path.GetFileNameWithoutExtension(exe)).Any(p => p.Id == pid))
                        Application.Exit();
                };
                lifetime.Start();
                if (id == "guest")
                {
                    Launch("main", "");
                    return 0;
                }

                if (args[0] == "ui")
                    return RunAction();
                return 1;
            }
        }
        catch (Exception e)
        {
            Diagnostic(e, 0);
            // Headless maintenance must always return to its caller.
            if (authMode == "ui" || authMode == "auth" || authMode == "visibility" || authMode == "owner")
                try { Warn(!String.IsNullOrEmpty(e.Message) && CatalogStrings.Values.ContainsValue(e.Message)
                    ? e.Message : T("profile.connect")); } catch (Exception) { }
            return 1;
        }
    }
}
