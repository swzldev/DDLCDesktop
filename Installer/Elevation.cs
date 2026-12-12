using System.ComponentModel;
using System.Diagnostics;
using System.Security.Principal;

namespace Installer
{
    /// <summary>
    /// Restarting the installer as administrator, only when a chosen folder needs it. The
    /// new copy gets the choices made so far on its command line (see
    /// <see cref="InstallerContext.ToArgs"/>) and opens on the same page.
    /// </summary>
    internal static class Elevation
    {
        private const int ERROR_CANCELLED = 1223;

        public static bool IsElevated
        {
            get
            {
                using WindowsIdentity identity = WindowsIdentity.GetCurrent();
                return new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
            }
        }

        /// <summary>
        /// Explains <paramref name="problem"/> and offers to restart as administrator with
        /// <paramref name="args"/>. Returns true if the restart happened, in which case this
        /// copy is closing.
        /// </summary>
        public static bool OfferRestart(string problem, IEnumerable<string> args)
        {
            if (IsElevated)
            {
                MessageBox.Show(problem + "\r\n\r\nThis happens even with administrator permission, so please choose a different folder.", "Folder Not Accessible", MessageBoxButtons.OK, MessageBoxIcon.Error);
                return false;
            }

            DialogResult answer = MessageBox.Show(problem + "\r\n\r\nRestart the installer as administrator to use this folder?", "Administrator Permission Needed", MessageBoxButtons.YesNo, MessageBoxIcon.Warning);
            if (answer != DialogResult.Yes)
            {
                return false;
            }

            ProcessStartInfo psi = new()
            {
                FileName = Environment.ProcessPath!,
                UseShellExecute = true,
                Verb = "runas",
            };
            foreach (string arg in args)
            {
                psi.ArgumentList.Add(arg);
            }

            try
            {
                Process.Start(psi);
            }
            catch (Win32Exception e) when (e.NativeErrorCode == ERROR_CANCELLED)
            {
                // The user said no to the UAC prompt: stay here.
                return false;
            }
            Application.Exit();
            return true;
        }

        /// <summary>
        /// Starts a program with the signed-in user's normal rights, even from an installer
        /// running as administrator (Explorer starts it, and Explorer is never elevated).
        /// </summary>
        public static void StartUnelevated(string exe, string workingDirectory)
        {
            if (!IsElevated)
            {
                Process.Start(new ProcessStartInfo { FileName = exe, WorkingDirectory = workingDirectory });
                return;
            }
            ProcessStartInfo psi = new()
            {
                FileName = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "explorer.exe"),
                UseShellExecute = false,
            };
            psi.ArgumentList.Add(exe);
            Process.Start(psi);
        }

        /// <summary>Opens <paramref name="url"/> in the default browser, never as administrator.</summary>
        public static void OpenUrlUnelevated(string url)
        {
            if (!IsElevated)
            {
                Process.Start(new ProcessStartInfo { FileName = url, UseShellExecute = true });
                return;
            }
            ProcessStartInfo psi = new()
            {
                FileName = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "explorer.exe"),
                UseShellExecute = false,
            };
            psi.ArgumentList.Add(url);
            Process.Start(psi);
        }
    }
}
