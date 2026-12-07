using System.Security.AccessControl;
using System.Security.Principal;
using IWshRuntimeLibrary;

namespace Installer
{
    public partial class OptionsPage : UserControl, IWizardPage
    {
        private readonly MainForm mf;
        private readonly InstallerContext ctx;

        public string Title => "Options";
        public string Description => "Installation options.";
        public ButtonLayout ButtonLayout => ButtonLayout.BackInstall;

        public bool CanButtonRight() => false;
        public bool CanButtonLeft() => true;
        public void OnEnterPage()
        {
            createStartMenuShortcut.Checked = ctx.createStartMenuShortcut;
            createDesktopShortcut.Checked = ctx.createDesktopShortcut;

            // Restarted as administrator to install into this folder.
            if (!string.IsNullOrEmpty(ctx.requestedInstallFolder))
            {
                string folder = ctx.requestedInstallFolder;
                ctx.requestedInstallFolder = string.Empty;
                UseFolder(folder);
                return;
            }
            SetDefaultInstallPath();
        }
        public void OnLeavePage() { }

        public OptionsPage(MainForm mf, InstallerContext ctx)
        {
            this.mf = mf;
            this.ctx = ctx;
            InitializeComponent();
        }

        private bool ValidateInstallPath(string folder, out string? finalInstallPath, bool displayErrors = true)
        {
            finalInstallPath = null;
            if (string.IsNullOrEmpty(folder))
            {
                if (displayErrors) MessageBox.Show("Please select a valid folder.", "Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                return false;
            }

            if (!Directory.Exists(folder))
            {
                if (displayErrors) MessageBox.Show("The selected folder does not exist.", "Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                return false;
            }

            // Installing creates (or overwrites) the DDLCDesktop folder inside the chosen one.
            string target = Path.Combine(folder, "DDLCDesktop");
            if (!FolderAccess.CanWrite(Directory.Exists(target) ? target : folder))
            {
                if (displayErrors)
                {
                    Elevation.OfferRestart(
                        $"Installing DDLCDesktop in this folder needs administrator permission:\r\n{folder}",
                        ctx.ToArgs(InstallerContext.OptionsPage, installFolder: folder));
                }
                return false;
            }

            if (folder.Contains("OneDrive", StringComparison.OrdinalIgnoreCase))
            {
                if (!displayErrors) return false;
                var res = MessageBox.Show("The selected folder has been detected to be in OneDrive. This may cause issues with the installation. Do you want to continue?", "Warning", MessageBoxButtons.YesNo, MessageBoxIcon.Warning);
                if (res != DialogResult.Yes)
                {
                    return false;
                }
            }

            finalInstallPath = target;
            return true;
        }

        private void SetDefaultInstallPath()
        {
            string defaultInstallFolder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Documents");
            ValidateInstallPath(defaultInstallFolder, out string? installPath, false);

            if (installPath != null && Directory.Exists(installPath))
            {
                var res = MessageBox.Show($"A previous installation of DDLCDesktop has been detected at the default installation path ({installPath}). Do you want to overwrite it?", "Installation Detected", MessageBoxButtons.YesNo, MessageBoxIcon.Question);
                if (res != DialogResult.Yes)
                {
                    installPath = null;
                }
            }

            if (installPath != null)
            {
                UpdateInstallPath(installPath);
            }
            else
            {
                MessageBox.Show("Could not find a valid default installation path. Please select manually.", "Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                UpdateCanInstall();
            }
        }

        private void UpdateInstallPath(string path)
        {
            textBox1.Text = path;
            ctx.installPath = path;
            UpdateCanInstall();
        }

        private void UpdateCanInstall()
        {
            mf.SetButtonsEnabled(true, !string.IsNullOrEmpty(ctx.installPath));
        }

        private void button1_Click(object sender, EventArgs e)
        {
            FolderBrowserDialog fbd = new();
            if (fbd.ShowDialog() == DialogResult.OK)
            {
                UseFolder(fbd.SelectedPath);
            }
        }

        /// <summary>Installs into <paramref name="folder"/> if it can be used, asking before overwriting.</summary>
        private void UseFolder(string folder)
        {
            if (ValidateInstallPath(folder, out string? finalPath, true))
            {
                if (Directory.Exists(finalPath))
                {
                    var res = MessageBox.Show("A DDLCDesktop installation has been detected in the selected folder. Do you want to overwrite it?", "Installation Detected", MessageBoxButtons.YesNo, MessageBoxIcon.Question);
                    if (res != DialogResult.Yes)
                    {
                        UpdateCanInstall();
                        return;
                    }
                }

                UpdateInstallPath(finalPath!);
            }
            else
            {
                UpdateCanInstall();
            }
        }

        private void createStartMenuShortcut_CheckedChanged(object sender, EventArgs e)
        {
            ctx.createStartMenuShortcut = createStartMenuShortcut.Checked;
        }

        private void createDesktopShortcut_CheckedChanged(object sender, EventArgs e)
        {
            ctx.createDesktopShortcut = createDesktopShortcut.Checked;
        }

    }
}
