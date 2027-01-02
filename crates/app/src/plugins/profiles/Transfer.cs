// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Tasks;
using Map = System.Collections.Generic.Dictionary<string, object>;

static partial class Program
{
    static readonly StringComparer PathComparison = StringComparer.OrdinalIgnoreCase;

    static bool DrivePath(string text)
    {
        return text != null && text.Length >= 3 && text[1] == ':' && text[2] == '\\' &&
            ((text[0] >= 'A' && text[0] <= 'Z') || (text[0] >= 'a' && text[0] <= 'z'));
    }

    // Purely lexical: avoid resolving a network path, junction or disconnected drive.
    static string PathKey(string text)
    {
        if (String.IsNullOrEmpty(text) || text.Length < 3 ||
            !(text[1] == ':' || text.StartsWith(@"\\", StringComparison.Ordinal) ||
              text.StartsWith("//", StringComparison.Ordinal))) return null;
        var path = text.Replace('/', '\\');
        if (path.StartsWith(@"\\?\UNC\", StringComparison.OrdinalIgnoreCase))
            path = @"\\" + path.Substring(8);
        else if (path.StartsWith(@"\\?\", StringComparison.Ordinal)) path = path.Substring(4);
        if (path.StartsWith(@"\\.\", StringComparison.Ordinal) ||
            (!DrivePath(path) && !path.StartsWith(@"\\", StringComparison.Ordinal))) return null;
        if (path.Length > 32767 || path.Any(Char.IsControl)) return null;
        bool local = DrivePath(path);
        int start = local ? 3 : 2;
        if (path.IndexOf(@"\\", start, StringComparison.Ordinal) >= 0 ||
            path.IndexOf(@"\.", StringComparison.Ordinal) >= 0)
        {
            var parts = new List<string>();
            foreach (var item in path.Substring(start).Split('\\'))
            {
                if (item == "" || item == ".") continue;
                if (item == "..")
                {
                    if (parts.Count <= (local ? 0 : 2)) return null;
                    parts.RemoveAt(parts.Count - 1);
                }
                else parts.Add(item);
            }
            path = path.Substring(0, start) + String.Join("\\", parts);
        }
        if (!local && (path.Length <= 2 || path.IndexOf('\\', 2) < 3)) return null;
        var trimmed = path.TrimEnd('\\');
        return local && trimmed.Length == 2 ? path.Substring(0, 3) : trimmed;
    }

    static bool Under(string path, string prefix)
    {
        return path.StartsWith(prefix, StringComparison.OrdinalIgnoreCase) &&
            (path.Length == prefix.Length || prefix.EndsWith("\\", StringComparison.Ordinal) || path[prefix.Length] == '\\');
    }

    static readonly Dictionary<string, string> KnownIds = new Dictionary<string, string>
    {
        {"Desktop", "B4BFCC3A-DB2C-424C-B029-7FE99A87C641"},
        {"Documents", "FDD39AD0-238F-46AF-ADB4-6C85480369C7"},
        {"Downloads", "374DE290-123F-4565-9164-39C4925E467B"},
        {"Pictures", "33E28130-4E1E-4676-835A-98395C3BC3BB"},
        {"Music", "4BD8D571-6D19-48D3-BE97-422220080E43"},
        {"Videos", "18989B1D-99B5-455B-841C-AB7C74E4DDFC"}
    };

    [DllImport("shell32.dll", ExactSpelling = true)]
    static extern int SHGetKnownFolderPath(ref Guid folder, uint flags, IntPtr token, out IntPtr value);

    static Dictionary<string, string> KnownFolders()
    {
        var result = new Dictionary<string, string>();
        foreach (var pair in KnownIds)
        {
            var guid = new Guid(pair.Value);
            IntPtr ptr;
            int hr = SHGetKnownFolderPath(ref guid, 0x4000, IntPtr.Zero, out ptr); // KF_FLAG_DONT_VERIFY
            try
            {
                var path = hr == 0 ? PathKey(Marshal.PtrToStringUni(ptr)) : null;
                if (path != null && path.Length > 3) result[pair.Key] = path;
            }
            finally { Marshal.FreeCoTaskMem(ptr); }
        }
        return result;
    }

    static Dictionary<string, string> LocalVolumes(IEnumerable<string> drives)
    {
        var local = drives.ToArray();
        var volumes = new Dictionary<string, string>(PathComparison);
        if (local.Length == 0) return volumes;
        var lookup = Task.Run(() => ReadLabels(local));
        // A partial inventory could make a duplicated label look unique.
        return lookup.Wait(250) ? lookup.Result : volumes;
    }

    static Dictionary<string, string> ReadLabels(string[] drives)
    {
        var volumes = new Dictionary<string, string>(PathComparison);
        foreach (var drive in drives)
        {
            try
            {
                var info = new DriveInfo(drive);
                if (info.DriveType != DriveType.Fixed && info.DriveType != DriveType.Removable) continue;
                var name = info.VolumeLabel;
                if (!String.IsNullOrWhiteSpace(name)) volumes[drive] = name;
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            catch (System.Security.SecurityException) { }
        }
        return volumes;
    }

    static string[] DriveHints(Meta meta)
    {
        if (meta.Volumes == null || meta.Volumes.Count == 0) return new string[0];
        return DriveHints(meta.Volumes, LocalVolumes(Environment.GetLogicalDrives()));
    }

    static string[] DriveHints(Dictionary<string, string> source, Dictionary<string, string> target)
    {
        // Hints never become rules without an explicit click.
        return source.Where(s => DrivePath(s.Key) && s.Key.Length == 3 && !String.IsNullOrWhiteSpace(s.Value)
                && source.Values.Count(v => PathComparison.Equals(v, s.Value)) == 1)
            .Select(s => new { From = s.Key, Matches = target.Where(t => PathComparison.Equals(t.Value, s.Value)).ToArray() })
            .Where(h => h.Matches.Length == 1 && !PathComparison.Equals(h.From, h.Matches[0].Key))
            .Select(h => h.From + " => " + h.Matches[0].Key).ToArray();
    }

    // A manifest must not reveal a username, folder or volume that the user excluded.
    sealed class SourceInfo
    {
        readonly Dictionary<string, string> known;
        readonly HashSet<string> drives = new HashSet<string>(PathComparison);
        readonly HashSet<string> used = new HashSet<string>();
        public SourceInfo(Dictionary<string, string> paths) { known = paths; }
        public void Observe(object value)
        {
            if (value is string)
            {
                var path = PathKey((string)value);
                if (path == null) return;
                if (DrivePath(path)) drives.Add(path.Substring(0, 3));
                foreach (var pair in known)
                    if (!used.Contains(pair.Key) && Under(path, pair.Value)) used.Add(pair.Key);
            }
            else if (value is Map)
                foreach (var item in (Map)value) { Observe(item.Key); Observe(item.Value); }
            else if (value is IEnumerable)
                foreach (var item in (IEnumerable)value) Observe(item);
        }
        public void Complete(Meta meta)
        {
            meta.Known = used.ToDictionary(key => key, key => known[key]);
            meta.Volumes = LocalVolumes(drives);
        }
    }

    // Resolve only path references. Keep the rule table untouched during migration
    // so that missing values, explicit false and marker mode zero stay distinct.
    const long MaxViewPathBytes = 128L * 1024 * 1024;
    static Map OpenViewTable(Map views)
    {
        object raw;
        if (views == null) throw new InvalidDataException(T("profile.invalid"));
        if (!views.TryGetValue("options", out raw)) return null;
        var table = raw as Map;
        if (table == null) throw new InvalidDataException(T("profile.invalid"));
        if (!table.ContainsKey("format") && !table.ContainsKey("fields") &&
            !table.ContainsKey("rules") && !table.ContainsKey("groups")) return null;
        var invalid = new InvalidDataException(T("profile.invalid"));
        if (table.Count != 4 || !table.TryGetValue("format", out raw) || !Object.Equals(raw, 2)) throw invalid;
        var columns = table.TryGetValue("fields", out raw) ? raw as IList : null;
        var rules = table.TryGetValue("rules", out raw) ? raw as IList : null;
        var groups = table.TryGetValue("groups", out raw) ? raw as IList : null;
        if (columns == null || columns.Count == 0 || rules == null || groups == null || groups.Count == 0)
            throw invalid;
        var seen = new HashSet<string>();
        var limits = new List<int>();
        foreach (var field in columns)
        {
            var name = field as string;
            if (!seen.Add(name)) throw invalid;
            switch (name)
            {
                case "tree": case "hidden": case "extensions": case "thumbnails": case "sizes":
                case "descendants": limits.Add(2); break;
                case "density": limits.Add(3); break;
                case "markers": limits.Add(256); break;
                default: throw invalid;
            }
        }
        foreach (var value in rules)
        {
            var row = value as IList;
            if (row == null || row.Count != columns.Count) throw invalid;
            bool specified = false;
            for (int i = 0; i < row.Count; i++)
            {
                if (!(row[i] is int) || (int)row[i] < 0 || (int)row[i] > limits[i]) throw invalid;
                if ((int)row[i] != 0 && (string)columns[i] != "descendants") specified = true;
            }
            if (!specified) throw invalid;
        }
        var options = new Map();
        var paths = new HashSet<string>(PathComparison);
        long remaining = MaxViewPathBytes;
        foreach (var value in groups)
        {
            var group = value as IList;
            if (group == null || group.Count != 3) throw invalid;
            var prefix = group[0] as string;
            var names = group[1] as IList;
            var ids = group[2] as IList;
            if (prefix == null || (prefix.Length != 0 && !prefix.EndsWith("\\", StringComparison.Ordinal))
                || names == null || ids == null || names.Count == 0 || names.Count != ids.Count) throw invalid;
            var bytes = utf.GetByteCount(prefix);
            for (int i = 0; i < names.Count; i++)
            {
                var name = names[i] as string;
                if (name == null || !(ids[i] is int) || (int)ids[i] < 0 || (int)ids[i] >= rules.Count) throw invalid;
                remaining -= bytes + utf.GetByteCount(name);
                if (remaining < 0) throw new InvalidDataException(T("profile.limit"));
                var path = prefix + name;
                if (path.Length == 0 || !paths.Add(PathKey(path) ?? path)) throw invalid;
                options.Add(path, ids[i]);
            }
        }
        views["options"] = options;
        return table;
    }

    static void CloseViewTable(Map views, Map table)
    {
        var entries = (Map)views["options"];
        if (entries.Keys.Sum(path => (long)utf.GetByteCount(path)) > MaxViewPathBytes)
            throw new InvalidDataException(T("profile.limit"));
        var groups = entries.GroupBy(x => x.Key.Substring(0, x.Key.LastIndexOf('\\') + 1));
        var result = new List<object>();
        var singles = new List<KeyValuePair<string, object>>();
        foreach (var group in groups)
        {
            if (group.Key == "" || group.Count() == 1) { singles.AddRange(group); continue; }
            result.Add(new object[] { group.Key, group.Select(x => x.Key.Substring(group.Key.Length)).ToArray(),
                group.Select(x => x.Value).ToArray() });
        }
        if (singles.Count != 0) result.Add(new object[] { "", singles.Select(x => x.Key).ToArray(),
            singles.Select(x => x.Value).ToArray() });
        table["groups"] = result;
        views["options"] = table;
    }

    sealed class Transfer
    {
        readonly List<KeyValuePair<string, string>> rules = new List<KeyValuePair<string, string>>();
        readonly Dictionary<string, string> changes = new Dictionary<string, string>(PathComparison);
        readonly HashSet<string> paths = new HashSet<string>(PathComparison);
        readonly List<string> collisions = new List<string>();
        readonly HashSet<string> replacements = new HashSet<string>();
        public int PathCount { get { return paths.Count; } }
        public bool Blocked { get { return collisions.Count != 0; } }

        public Transfer(string manual, Dictionary<string, string> source = null, Dictionary<string, string> target = null)
        {
            foreach (string line in (manual ?? "").Split('\n'))
            {
                if (String.IsNullOrWhiteSpace(line)) continue;
                var pair = line.Split(new[] { "=>" }, StringSplitOptions.None);
                var a = pair.Length == 2 ? PathKey(pair[0].Trim()) : null;
                var b = pair.Length == 2 ? PathKey(pair[1].Trim()) : null;
                if (a == null || b == null) throw new InvalidDataException(T("profile.bad_rule"));
                rules.Add(new KeyValuePair<string, string>(a, b));
            }
            if (source == null || target == null) return;
            // Manual rules always win. Never infer roots from the spelling of a username.
            var roots = source.Where(p => KnownIds.ContainsKey(p.Key) && p.Value != null && p.Value.Length > 3
                && PathKey(p.Value) == p.Value).ToArray();
            foreach (var p in roots.OrderByDescending(p => p.Value.Length))
            {
                string mapped;
                if (target.TryGetValue(p.Key, out mapped) &&
                    roots.Count(r => PathComparison.Equals(p.Value, r.Value)) == 1)
                    rules.Add(new KeyValuePair<string, string>(p.Value, mapped));
            }
        }

        public string MapPath(string text)
        {
            var path = PathKey(text);
            if (path == null) return text;
            foreach (var pair in rules)
            {
                if (!Under(path, pair.Key)) continue;
                if (!PathComparison.Equals(pair.Key, pair.Value))
                {
                    if (!changes.ContainsKey(pair.Key)) changes.Add(pair.Key, pair.Value);
                    var suffix = path.Substring(pair.Key.Length).TrimStart('\\');
                    path = suffix == "" ? pair.Value : pair.Value.TrimEnd('\\') + "\\" + suffix;
                    text = path;
                }
                break;
            }
            paths.Add(path);
            return text;
        }

        readonly HashSet<string> existing = new HashSet<string>(PathComparison);
        public void Overlaps(IEnumerable<string> before, IEnumerable<string> incoming)
        {
            var keys = new HashSet<string>(before.Select(PathKey), PathComparison);
            foreach (var key in incoming.Select(PathKey))
                if (key != null && keys.Contains(key)) existing.Add(key);
        }

        public void Replacing(string name) { replacements.Add(name); }

        public void Collision(string first, string second, string dest)
        {
            if (collisions.Count < 6)
                collisions.Add(first + "\n" + second + "\n→ " + dest);
        }

        public object Remap(object value)
        {
            if (value is Map)
            {
                var result = new Map();
                Dictionary<string, string> keys = null;
                foreach (var item in (Map)value)
                {
                    var key = MapPath(item.Key);
                    var identity = PathKey(key);
                    if (identity != null)
                    {
                        if (keys == null) keys = new Dictionary<string, string>(PathComparison);
                        string prior;
                        if (keys.TryGetValue(identity, out prior)) { Collision(prior, item.Key, key); continue; }
                        keys.Add(identity, item.Key);
                    }
                    result.Add(key, Remap(item.Value));
                }
                return result;
            }
            if (value is string) return MapPath((string)value);
            if (value is IEnumerable) return ((IEnumerable)value).Cast<object>().Select(Remap).ToArray();
            return value;
        }

        public void CheckFavorites(Map settings)
        {
            // Tabs and history may intentionally refer to a location repeatedly.
            // Validate only collections whose members are unique by path.
            foreach (string section in new[] { "favorites", "favorite_files", "pinned" })
            {
                object raw;
                if (!settings.TryGetValue(section, out raw) || !(raw is IEnumerable)) continue;
                var seen = new Dictionary<string, string>(PathComparison);
                foreach (var source in ((IEnumerable)raw).OfType<string>())
                {
                    string key = PathKey(MapPath(source)), prior;
                    if (key == null) continue;
                    if (seen.TryGetValue(key, out prior) && !PathComparison.Equals(PathKey(prior), PathKey(source)))
                        Collision(prior, source, key);
                    else seen[key] = source;
                }
            }
        }

        // The folders array and options map may legitimately describe the same folder.
        // Two distinct sources converging to that folder must be reviewed, even across containers.
        public void CheckFolders(Map views)
        {
            var seen = new Dictionary<string, string>(PathComparison);
            foreach (var path in ViewPaths(views, false))
                seen[PathKey(MapPath(path)) ?? path] = path;
            var entries = new HashSet<string>(PathComparison);
            foreach (string source in ViewPaths(views, true))
            {
                string key = PathKey(MapPath(source)), other;
                if (key == null) continue;
                bool duplicate = !entries.Add(key);
                if (seen.TryGetValue(key, out other) && (duplicate || !PathComparison.Equals(PathKey(other), PathKey(source))))
                    Collision(other, source, key);
                else seen[key] = source;
            }
        }

        public string Preview(Func<string, bool> probe = null)
        {
            if (Blocked) return T("profile.colliding") + "\n" + String.Join("\n\n", collisions);
            var lines = new List<string>();
            if (replacements.Count > 0)
                lines.Add(T("profile.replacing") + "\n" + String.Join(" · ", replacements));
            if (existing.Count != 0)
                lines.Add(T("profile.overlap").Replace("#n", existing.Count.ToString()) + "\n" + String.Join("\n", existing.Take(4)));
            foreach (var rule in changes)
                lines.Add(rule.Key + " → " + rule.Value);
            if (paths.Count == 0) return String.Join("\n\n", lines);
            var missing = new List<string>();
            var pending = new HashSet<string>(paths, PathComparison);
            // Avoid UNC, mapped and absent drives. One bounded worker, no network fan-out.
            // Even a fixed local path can cross a reparse point or stalled storage.
            var candidates = paths.Where(DrivePath).Take(96).ToArray();
            if (candidates.Length > 0)
            {
                var checkedPaths = new List<KeyValuePair<string, bool>>();
                var stop = new System.Threading.CancellationTokenSource();
                var task = Task.Run(() =>
                {
                    var fixedDrives = new Dictionary<string, bool>(PathComparison);
                    foreach (var path in candidates)
                    {
                        if (stop.IsCancellationRequested) break;
                        string root = path.Substring(0, 3);
                        bool local;
                        try
                        {
                            if (!fixedDrives.TryGetValue(root, out local))
                                fixedDrives[root] = local = new DriveInfo(root).DriveType == DriveType.Fixed;
                            if (!local) continue;
                            bool found = true;
                            if (probe == null) File.GetAttributes(path);
                            else found = probe(path);
                            lock (checkedPaths) checkedPaths.Add(new KeyValuePair<string, bool>(path, found));
                        }
                        catch (Exception e)
                        {
                            if (e is DirectoryNotFoundException || e is FileNotFoundException)
                                lock (checkedPaths) checkedPaths.Add(new KeyValuePair<string, bool>(path, false));
                            else if (!(e is IOException || e is UnauthorizedAccessException || e is ArgumentException ||
                                    e is NotSupportedException || e is System.Security.SecurityException)) throw;
                        }
                    }
                });
                if (!task.Wait(160)) stop.Cancel();
                lock (checkedPaths)
                    foreach (var item in checkedPaths)
                    {
                        pending.Remove(item.Key);
                        if (!item.Value) missing.Add(item.Key);
                    }
            }
            if (missing.Count > 0) lines.Add(T("profile.missing").Replace("#n", missing.Count.ToString()) +
                "\n" + String.Join("\n", missing.Take(6)));
            if (pending.Count > 0) lines.Add(T("profile.unchecked").Replace("#n", pending.Count.ToString()) +
                "\n" + String.Join("\n", pending.Take(4)));
            return String.Join("\n\n", lines);
        }
    }
}
