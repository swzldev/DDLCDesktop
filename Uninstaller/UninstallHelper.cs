using Microsoft.Win32;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Security;

namespace Uninstaller
{
    internal static class UninstallHelper
    {
        private const string RUN_KEY = @"Software\Microsoft\Windows\CurrentVersion\Run";
        private const string APP_NAME = "DDLCDesktop";

        /// <summary>Where the app keeps settings, chat history and logs (%APPDATA%\DDLCDesktop).</summary>
        public static string UserDataDir =>
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), APP_NAME);

        /// <summary>Whether there is anything of the user's to offer deleting.</summary>
        public static bool HasUserData => Directory.Exists(UserDataDir) || HasSavedApiKey();

        public static void Uninstall(string installPath, bool deleteUserData)
        {
            CleanRegistry();
            CleanShortcuts();
            DeleteFiles(installPath);
            if (deleteUserData)
            {
                if (Directory.Exists(UserDataDir))
                {
                    Directory.Delete(UserDataDir, recursive: true);
                }
                DeleteApiKey();
            }
        }

        /// <summary>
        /// Whether files can be created and deleted in <paramref name="folder"/> with this
        /// process's rights (a protected folder like Program Files needs administrator).
        /// </summary>
        public static bool CanModify(string folder)
        {
            string probe = Path.Combine(folder, ".ddlcdesktop-uninstall-test-" + Guid.NewGuid().ToString("N"));
            try
            {
                File.WriteAllText(probe, "");
                File.Delete(probe);
                return true;
            }
            catch (Exception e) when (e is UnauthorizedAccessException or IOException or SecurityException)
            {
                return false;
            }
        }

        /// <summary>
        /// The app keeps the API key in Windows Credential Manager under this name
        /// (DDLCDesktop's secrets.rs: user "api_key", service "DDLCDesktop").
        /// </summary>
        private const string API_KEY_CREDENTIAL = "api_key.DDLCDesktop";
        /// <summary>Keys of the backup services, if they were set.</summary>
        private const string GEMINI_KEY_CREDENTIAL = "gemini_key.DDLCDesktop";
        private const string GROQ_KEY_CREDENTIAL = "groq_key.DDLCDesktop";
        private const int CRED_TYPE_GENERIC = 1;

        [DllImport("advapi32.dll", EntryPoint = "CredDeleteW", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool CredDelete(string target, int type, int flags);

        [DllImport("advapi32.dll", EntryPoint = "CredReadW", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool CredRead(string target, int type, int flags, out IntPtr credential);

        [DllImport("advapi32.dll")]
        private static extern void CredFree(IntPtr buffer);

        private static bool HasSavedApiKey()
        {
            if (!CredRead(API_KEY_CREDENTIAL, CRED_TYPE_GENERIC, 0, out IntPtr credential)
                && !CredRead(GEMINI_KEY_CREDENTIAL, CRED_TYPE_GENERIC, 0, out credential)
                && !CredRead(GROQ_KEY_CREDENTIAL, CRED_TYPE_GENERIC, 0, out credential))
            {
                return false;
            }
            CredFree(credential);
            return true;
        }

        private static void DeleteApiKey()
        {
            // Fails harmlessly if there is no saved key.
            CredDelete(API_KEY_CREDENTIAL, CRED_TYPE_GENERIC, 0);
            CredDelete(GEMINI_KEY_CREDENTIAL, CRED_TYPE_GENERIC, 0);
            CredDelete(GROQ_KEY_CREDENTIAL, CRED_TYPE_GENERIC, 0);
        }

        private static void CleanRegistry()
        {
            using RegistryKey? key = Registry.CurrentUser.OpenSubKey(RUN_KEY, writable: true);
            key?.DeleteValue(APP_NAME, throwOnMissingValue: false);
        }

        private static void CleanShortcuts()
        {
            string desktopEntry = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Desktop), "DDLC Desktop.lnk");
            if (File.Exists(desktopEntry))
                File.Delete(desktopEntry);

            // The installer's Start Menu folder (Start Menu\Programs\DDLCDesktop), and the one
            // older uninstallers looked for.
            string[] startMenuFolders =
            [
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), APP_NAME),
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.StartMenu), "DDLC Desktop"),
            ];
            foreach (string folder in startMenuFolders)
            {
                if (Directory.Exists(folder))
                    Directory.Delete(folder, true);
            }
        }

        private static void DeleteFiles(string installPath)
        {
            if (Directory.Exists(installPath))
                Directory.Delete(installPath, recursive: true);
        }

        /// <summary>
        /// Deletes this temporary copy of the uninstaller once it has exited (a running
        /// executable can't delete itself).
        /// </summary>
        public static void DeleteSelfAfterExit()
        {
            string self = Environment.ProcessPath!;
            if (!self.StartsWith(Path.GetTempPath(), StringComparison.OrdinalIgnoreCase))
                return;
            try
            {
                Process.Start(new ProcessStartInfo
                {
                    FileName = Path.Combine(Environment.SystemDirectory, "cmd.exe"),
                    // ping waits about two seconds, giving this process time to exit.
                    Arguments = $"/c ping 127.0.0.1 -n 3 > nul & del /f /q \"{self}\"",
                    CreateNoWindow = true,
                    UseShellExecute = false,
                    WorkingDirectory = Path.GetTempPath(),
                });
            }
            catch (Exception)
            {
                // Only a leftover file in %TEMP%.
            }
        }
    }
}
