using System;
using System.Collections.Generic;
using System.Text;
using System.Windows.Forms;
using System.Diagnostics;
using System.ComponentModel;

namespace Uninstaller
{
    internal class MainApplication : ApplicationContext
    {
        private readonly string[] _args;

        /// <summary>Passed to the relaunched copy when the user chose to delete their data.</summary>
        private const string DeleteUserDataArg = "--delete-user-data";

        private const int ERROR_CANCELLED = 1223;

        public MainApplication(string[] args)
        {
            _args = args;

            if (_args.Length >= 2 && _args[0] == "--install-dir")
            {
                RunUninstall(_args[1], _args.Contains(DeleteUserDataArg));
            }
            else
            {
                ValidateEnv();
                BeginPipeline();
            }
        }

        private static void ValidateEnv()
        {
            Process[] activeProcesses = Process.GetProcessesByName("DDLCDesktop");
            if (activeProcesses.Length > 0)
            {
                MessageBox.Show("DDLCDesktop is currently running. Please close the application before uninstalling.", "Uninstall Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                Environment.Exit(0);
                return;
            }

            string installDir = AppDomain.CurrentDomain.BaseDirectory;
            if (!File.Exists(Path.Combine(installDir, "DDLCDesktop.exe")))
            {
                MessageBox.Show("DDLCDesktop does not appear to be installed in this directory. Please run this uninstaller from the DDLCDesktop installation directory.", "Uninstall Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                Environment.Exit(0);
                return;
            }
        }

        private static void BeginPipeline()
        {
            var res = MessageBox.Show("This application will uninstall DDLCDesktop from your system. Do you want to proceed?", "Uninstall DDLCDesktop", MessageBoxButtons.YesNo, MessageBoxIcon.Question);
            if (res == DialogResult.Yes)
            {
                RelaunchFromTemp(AskDeleteUserData());
            }
        }

        /// <summary>
        /// Asks whether to also delete the user's settings and chat history, which live outside
        /// the install folder. Kept by default so a reinstall picks up where the user left off.
        /// </summary>
        private static bool AskDeleteUserData()
        {
            string userDataDir = UninstallHelper.UserDataDir;
            if (!UninstallHelper.HasUserData)
            {
                return false;
            }
            var res = MessageBox.Show($"Do you also want to delete your DDLCDesktop settings, chat history and saved API key?\r\n\r\nThey are stored in {userDataDir}. Choose 'No' to keep them in case you install DDLCDesktop again.", "Delete User Data", MessageBoxButtons.YesNo, MessageBoxIcon.Question, MessageBoxDefaultButton.Button2);
            return res == DialogResult.Yes;
        }

        private static void RelaunchFromTemp(bool deleteUserData)
        {
            string installDir = AppDomain.CurrentDomain.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar);
            string selfPath = Environment.ProcessPath!;
            string tempExePath = Path.Combine(Path.GetTempPath(), "DDLCDesktop_Uninstaller.exe");

            File.Copy(selfPath, tempExePath, overwrite: true);

            // A protected install folder (e.g. Program Files) needs administrator rights to
            // delete, so only then the copy asks for them.
            bool elevate = !UninstallHelper.CanModify(installDir);
            ProcessStartInfo psi = new()
            {
                FileName = tempExePath,
                Arguments = $"--install-dir \"{installDir}\"" + (deleteUserData ? " " + DeleteUserDataArg : ""),
                UseShellExecute = elevate,
                WorkingDirectory = Path.GetTempPath()
            };
            if (elevate)
            {
                psi.Verb = "runas";
            }

            try
            {
                Process.Start(psi);
            }
            catch (Win32Exception e) when (e.NativeErrorCode == ERROR_CANCELLED)
            {
                MessageBox.Show("Uninstalling DDLCDesktop from this folder needs administrator permission, so nothing was removed.", "Uninstall Cancelled", MessageBoxButtons.OK, MessageBoxIcon.Information);
            }

            Environment.Exit(0);
        }

        private static void RunUninstall(string installDir, bool deleteUserData)
        {
            try
            {
                UninstallHelper.Uninstall(installDir, deleteUserData);
                MessageBox.Show("Application uninstalled successfully.", "Uninstall Successful", MessageBoxButtons.OK, MessageBoxIcon.Information);
            }
            catch (Exception ex)
            {
                MessageBox.Show($"An error occurred during uninstallation: {ex.Message}", "Uninstall Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
            finally
            {
                UninstallHelper.DeleteSelfAfterExit();
                Environment.Exit(0);
            }
        }
    }
}
