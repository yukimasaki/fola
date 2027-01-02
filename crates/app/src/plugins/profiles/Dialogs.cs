// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.
using System;
using System.IO;
using System.Diagnostics;
using System.Threading;
using System.Runtime.InteropServices;

static partial class Program
{
    sealed class Answer
    {
        public string text = "";
        public int target = 0;
        public bool move = false;
        public bool[] selected = null;
    }

    // The secondary action returns to the import form with the user's edits.
    static bool Review(string message)
    {
        return Prompt("review", T("profile.import_items"), message) != null;
    }

    [DllImport("user32.dll")]
    static extern bool AllowSetForegroundWindow(int processId);

    // Flutto can still be locked, or not have a window at all. Use its minimal
    // GPUI host without starting another profile. No secret in argv or on disk.
    static Answer Prompt(string kind, string title, string message, string value = "", object choices = null)
    {
        object masking = null;
        var appearance = new System.Collections.Generic.Dictionary<string, object>();
        if (id != null && current != null)
        {
            try
            {
                var settings = ReadSettings(id);
                settings.TryGetValue("masking", out masking);
                // Pass only presentation settings, never the session or file history.
                foreach (var key in new[] { "theme", "accent", "tint", "dark_shade", "font", "font_fallback",
                    "font_weight", "ui_scale", "text_size", "material", "glass_style", "frosted_glass",
                    "glass_strength", "glass_angle", "glass_opacity" })
                    if (settings.ContainsKey(key)) appearance[key] = settings[key];
            }
            catch (Exception e)
            {
                Diagnostic(e, 0);
                // Do not disclose a path-bearing prompt when masking cannot be read.
                if (kind != "warning") throw;
                message = T("profile.load");
            }
        }
        IntPtr owner = GetForegroundWindow();
        int active;
        if (owner == IntPtr.Zero || GetWindowThreadProcessId(owner, out active) == 0 || active != pid)
        {
            using (var parent = Process.GetProcessById(pid)) owner = parent.MainWindowHandle;
        }
        var start = new ProcessStartInfo(exe, "--flutto-profile-dialog")
        {
            UseShellExecute = false, RedirectStandardInput = true,
            RedirectStandardOutput = true, CreateNoWindow = true
        };
        using (var child = Process.Start(start))
        {
            AllowSetForegroundWindow(child.Id);
            using (var send = new StreamWriter(child.StandardInput.BaseStream, utf))
            {
                send.WriteLine(js.Serialize(new {
                    kind, title, message, value, choices, masking, appearance,
                    owner = owner.ToInt64(), pid,
                    language = Environment.GetEnvironmentVariable("FLUTTO_PROFILE_LANG") ?? "en",
                    ok = T(kind == "import" || kind == "review" ? "profile.import" : kind == "export" ? "profile.export" : "profile.ok"),
                    cancel = T(kind == "review" ? "profile.revise" : "profile.cancel"), add = T("profile.add")
                }));
                send.Flush();
                // Keep stdin open while the helper is alive. EOF dismisses an
                // orphaned prompt without approving the pending request.
                if (kind == "hello")
                {
                    try
                    {
                        for (int i = 0; i < 200 && !child.HasExited; i++)
                        {
                            child.Refresh();
                            var consentWindow = child.MainWindowHandle;
                            if (consentWindow != IntPtr.Zero)
                                return Hello.Verify(consentWindow) ? new Answer() : null;
                            Thread.Sleep(50);
                        }
                        return null;
                    }
                    finally { if (!child.HasExited) child.CloseMainWindow(); }
                }
                using (var reply = new StreamReader(child.StandardOutput.BaseStream, utf))
                {
                    var read = reply.ReadLineAsync();
                    using (var parent = Process.GetProcessById(pid))
                    {
                        while (!read.Wait(400))
                            if (parent.HasExited) return null;
                    }
                    var line = read.Result;
                    if (!child.WaitForExit(5000) || child.ExitCode != 0)
                        throw new IOException(T("profile.connect"));
                    return String.IsNullOrEmpty(line) ? null : js.Deserialize<Answer>(line);
                }
            }
        }
    }
}
