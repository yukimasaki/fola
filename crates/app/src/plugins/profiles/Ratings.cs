using System;
using System.IO;
using System.Linq;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using Map = System.Collections.Generic.Dictionary<string, object>;

static partial class Program
{
    const int RatingsSection = 12;
    const string RatingsKey = "star-rating";

    static string RatingDirectory(string profile)
    {
        var dir = Path.Combine(Dir(profile), "Metadata");
        var legacy = Path.Combine(Dir(profile), "Labs");
        return !File.Exists(Path.Combine(dir, "data.json")) && File.Exists(Path.Combine(legacy, "data.json")) ? legacy : dir;
    }

    static Map RatingConfig(string dir)
    {
        var file = Path.Combine(dir, "data.json");
        if (!File.Exists(file))
            return new Map { { "enabled", new string[0] }, { "values", new Map() } };
        var config = js.Deserialize<Map>(File.ReadAllText(file));
        if (!(config["values"] is Map) || !(config["enabled"] is System.Collections.IEnumerable))
            throw new InvalidDataException(T("profile.invalid"));
        return config;
    }

    // A logical snapshot includes committed WAL rows without packaging a database,
    // scripts, tags, or any Windows property write-back preferences.
    static byte[] ExportRatings(string profile, Map settings, SourceInfo source = null)
    {
        var dir = RatingDirectory(profile);
        var config = RatingConfig(dir);
        object enabled;
        if (!settings.TryGetValue("rating_plugin", out enabled) || enabled == null)
            settings["rating_plugin"] = ((System.Collections.IEnumerable)config["enabled"]).Cast<object>().Contains(RatingsKey);
        var db = Path.Combine(dir, "ratings.sqlite3");
        var rows = new Dictionary<string, int>();
        if (File.Exists(db))
        {
            using (var sql = new RatingDb(db, false))
                sql.Read(rows);
        }
        else if (config.ContainsKey("rating_db") && true.Equals(config["rating_db"]))
            throw new InvalidDataException(T("profile.invalid"));

        object old;
        if (((Map)config["values"]).TryGetValue(RatingsKey, out old))
            foreach (var item in (Map)old)
            {
                int v;
                if (!(item.Value is int) || (rows.TryGetValue(item.Key, out v) && v != (int)item.Value))
                    throw new InvalidDataException(T("profile.invalid"));
                rows[item.Key] = (int)item.Value;
            }
        using (var stream = new MemoryStream())
        {
            using (var writer = new StreamWriter(stream, utf))
            {
                writer.Write(rows.Count.ToString(System.Globalization.CultureInfo.InvariantCulture) + "\n");
                foreach (var row in rows)
                {
                    ValidateRating(row.Key, row.Value);
                    if (source != null) source.Observe(row.Key);
                    writer.Write((char)('0' + row.Value));
                    writer.Write('\t');
                    writer.Write(row.Key);
                    writer.Write('\n');
                    if (stream.Length > 33554432)
                        throw new InvalidDataException(T("profile.limit"));
                }
            }
            return stream.ToArray();
        }
    }

    static void ValidateRating(string path, int stars)
    {
        if (stars < 1 || stars > 5 || path.Length > 32767 || path.Any(Char.IsControl)
            || !(path.Length >= 3 && Char.IsLetter(path[0]) && path.Substring(1, 2) == @":\"
                || path.StartsWith(@"\\") && path.IndexOf('\\', 2) > 2 && path.TrimEnd('\\').Length > path.IndexOf('\\', 2)))
            throw new InvalidDataException(T("profile.invalid"));
    }

    static Dictionary<string, int> ReadRatings(byte[] bytes, Transfer plan)
    {
        var rows = new Dictionary<string, int>(StringComparer.Ordinal);
        var sources = new Dictionary<string, string>(PathComparison);
        if (bytes.Length == 0 || bytes[bytes.Length - 1] != 10)
            throw new InvalidDataException(T("profile.invalid"));
        using (var reader = new StringReader(utf.GetString(bytes)))
        {
            int expected;
            if (!int.TryParse(reader.ReadLine(), out expected) || expected < 0)
                throw new InvalidDataException(T("profile.invalid"));
            string line;
            while ((line = reader.ReadLine()) != null)
            {
                if (line.Length < 3 || line[1] != '\t')
                    throw new InvalidDataException(T("profile.invalid"));
                var path = line.Substring(2);
                int stars = line[0] - '0';
                ValidateRating(path, stars);
                var mapped = plan.MapPath(path);
                ValidateRating(mapped, stars);
                string other;
                string key = PathKey(mapped) ?? mapped;
                if (sources.TryGetValue(key, out other)) plan.Collision(other, path, mapped);
                else
                {
                    sources.Add(key, path);
                    rows.Add(mapped, stars);
                }
            }
            if (!plan.Blocked && rows.Count != expected)
                throw new InvalidDataException(T("profile.invalid"));
        }
        return rows;
    }

    static void RestoreRatings(string profile, Dictionary<string, int> rows, Action writeProfile)
    {
        var dir = RatingDirectory(profile);
        var file = Path.Combine(dir, "data.json");
        var db = Path.Combine(dir, "ratings.sqlite3");
        var config = RatingConfig(dir);
        if (rows.Count == 0 && !File.Exists(db) && !((Map)config["values"]).ContainsKey(RatingsKey))
        {
            writeProfile();
            return;
        }
        Directory.CreateDirectory(dir);
        var previous = File.Exists(file) ? File.ReadAllBytes(file) : null;
        var updateConfig = ((Map)config["values"]).Remove(RatingsKey)
            || !config.ContainsKey("rating_db") || !true.Equals(config["rating_db"]);
        config["rating_db"] = true;
        using (var sql = new RatingDb(db, true))
        {
            sql.Replace(rows);
            if (updateConfig) Json(file, config);
            try
            {
                writeProfile();
                sql.Exec("COMMIT");
            }
            catch
            {
                if (updateConfig)
                {
                    if (previous == null) File.Delete(file);
                    else Atomic(file, previous);
                }
                throw;
            }
        }
    }

    // Match labs/storage/sql.rs. Never pass archive contents to SQLite as SQL.
    sealed class RatingDb : IDisposable
    {
        IntPtr handle;
        const string Lib = "winsqlite3.dll";
        const CallingConvention C = CallingConvention.Cdecl;
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern int sqlite3_open_v2(byte[] path, out IntPtr db, int flags, IntPtr vfs);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern int sqlite3_close_v2(IntPtr db);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern int sqlite3_prepare16_v2(IntPtr db, string sql, int length, out IntPtr stmt, IntPtr tail);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern int sqlite3_step(IntPtr stmt);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern int sqlite3_finalize(IntPtr stmt);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern int sqlite3_reset(IntPtr stmt);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern IntPtr sqlite3_column_text16(IntPtr stmt, int col);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern int sqlite3_column_int(IntPtr stmt, int col);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern int sqlite3_bind_text16(IntPtr stmt, int index, string value, int length, IntPtr lifetime);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32), DllImport(Lib, CallingConvention = C, ExactSpelling = true, CharSet = CharSet.Unicode)]
        static extern int sqlite3_bind_int(IntPtr stmt, int index, int value);

        static void CheckCode(int code, int expected = 0)
        {
            if (code != expected)
                throw new IOException(T("profile.invalid") + " (SQLite " + code + ")");
        }

        public RatingDb(string path, bool write)
        {
            try
            {
                CheckCode(sqlite3_open_v2(utf.GetBytes(path + "\0"), out handle, write ? 6 : 1, IntPtr.Zero));
                Exec("PRAGMA busy_timeout=3000");
            }
            catch { Dispose(); throw; }
        }

        public void Dispose()
        {
            // Closing also rolls back an uncommitted replacement.
            if (handle != IntPtr.Zero) sqlite3_close_v2(handle);
            handle = IntPtr.Zero;
        }

        IntPtr Prepare(string sql)
        {
            IntPtr stmt;
            CheckCode(sqlite3_prepare16_v2(handle, sql, -1, out stmt, IntPtr.Zero));
            return stmt;
        }

        public void Exec(string sql)
        {
            var stmt = Prepare(sql);
            try
            {
                int code;
                do { code = sqlite3_step(stmt); } while (code == 100);
                CheckCode(code, 101);
            }
            finally { sqlite3_finalize(stmt); }
        }

        public void Read(Dictionary<string, int> rows)
        {
            var stmt = Prepare("SELECT dir,name,v FROM r");
            try
            {
                int code;
                while ((code = sqlite3_step(stmt)) == 100)
                {
                    var dir = Marshal.PtrToStringUni(sqlite3_column_text16(stmt, 0));
                    var name = Marshal.PtrToStringUni(sqlite3_column_text16(stmt, 1));
                    rows.Add(name.Length == 0 ? dir : dir.TrimEnd('\\') + "\\" + name, sqlite3_column_int(stmt, 2));
                }
                CheckCode(code, 101);
            }
            finally { sqlite3_finalize(stmt); }
        }

        public void Replace(Dictionary<string, int> rows)
        {
            Exec("BEGIN IMMEDIATE");
            Exec("CREATE TABLE IF NOT EXISTS r(dir TEXT NOT NULL,name TEXT NOT NULL,v INTEGER NOT NULL CHECK(v BETWEEN 1 AND 5),PRIMARY KEY(dir,name)) WITHOUT ROWID");
            Exec("CREATE INDEX IF NOT EXISTS stars ON r(v)");
            Exec("DELETE FROM r");
            var stmt = Prepare("INSERT INTO r VALUES(?,?,?)");
            try
            {
                foreach (var row in rows)
                {
                    var path = row.Key;
                    var split = path.LastIndexOf('\\');
                    int rootEnd = 2;
                    if (path.StartsWith(@"\\"))
                    {
                        int start = path.StartsWith(@"\\?\UNC\", StringComparison.OrdinalIgnoreCase) ? 8 : 2;
                        rootEnd = path.IndexOf('\\', path.IndexOf('\\', start) + 1);
                    }
                    var rootOnly = rootEnd < 0 || split == path.Length - 1;
                    var dir = rootOnly ? path : path.Substring(0, split == rootEnd ? split + 1 : split);
                    var name = rootOnly ? "" : path.Substring(split + 1);
                    CheckCode(sqlite3_reset(stmt));
                    CheckCode(sqlite3_bind_text16(stmt, 1, dir, -1, new IntPtr(-1)));
                    CheckCode(sqlite3_bind_text16(stmt, 2, name, -1, new IntPtr(-1)));
                    CheckCode(sqlite3_bind_int(stmt, 3, row.Value));
                    CheckCode(sqlite3_step(stmt), 101);
                }
            }
            finally { sqlite3_finalize(stmt); }
        }
    }
}
