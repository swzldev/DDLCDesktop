using System.IO.Compression;
using System.Reflection;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Configuration;

namespace Installer
{
    public partial class InstallPage : UserControl, IWizardPage
    {
        private readonly MainForm mf;
        private readonly InstallerContext ctx;

        public string Title => "Installing";
        public string Description => "DDLCDesktop is installing...";
        public ButtonLayout ButtonLayout => ButtonLayout.BackNext;

        public bool CanButtonRight() => false;
        public bool CanButtonLeft() => false;
        public void OnEnterPage()
        {
            BeginInstall();
        }
        public void OnLeavePage() { }

        public InstallPage(MainForm mf, InstallerContext ctx)
        {
            this.mf = mf;
            this.ctx = ctx;
            InitializeComponent();
        }

        private void BeginInstall()
        {
            // Each step reports its own error; the installer is closing after a failure.
            if (!RemoveOldAssets() || !ExtractInstallerFiles() || !ExtractRPAs())
            {
                return;
            }
            CreateShortcuts();
            mf.NextPage();
        }

        /// <summary>
        /// Deletes the game assets of an earlier install, before anything is changed. Files an
        /// older installer moved there may only be removable as administrator (see
        /// <see cref="FolderMove"/>); then this offers to restart as administrator.
        /// </summary>
        private bool RemoveOldAssets()
        {
            string assetsFolder = Path.Combine(ctx.installPath, "assets");
            if (!Directory.Exists(assetsFolder))
            {
                return true;
            }
            installStatusLabel.Text = "Removing old game assets...";
            Application.DoEvents();
            try
            {
                Directory.Delete(assetsFolder, true);
                return true;
            }
            catch (UnauthorizedAccessException ex)
            {
                // The options page takes the folder DDLCDesktop is installed in, not the
                // DDLCDesktop folder itself.
                string problem = $"The game assets from an earlier install can't be replaced without administrator permission:\r\n{assetsFolder}\r\n\r\n({ex.Message})";
                bool restarted = Elevation.OfferRestart(problem, ctx.ToArgs(InstallerContext.OptionsPage, installFolder: Path.GetDirectoryName(ctx.installPath)));
                if (!restarted)
                {
                    MessageBox.Show("Nothing was installed.", "Installation Stopped", MessageBoxButtons.OK, MessageBoxIcon.Information);
                    Application.Exit();
                }
                return false;
            }
            catch (Exception ex)
            {
                MessageBox.Show("An error occurred while removing the old game assets: " + ex.Message, "Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                Application.Exit();
                return false;
            }
        }

        private bool ExtractInstallerFiles()
        {
            installStatusLabel.Text = "Extracting files...";
            try
            {
                var assembly = Assembly.GetExecutingAssembly();
                string resourceName = InstallerResources.payloadZipResourceName;

                using Stream? stream = assembly.GetManifestResourceStream(resourceName);
                if (stream == null)
                {
                    throw new FileNotFoundException("Could not find embedded resource", resourceName);
                }

                using ZipArchive archive = new(stream);

                installProgress.Maximum = archive.Entries.Count;
                installProgress.Value = 0;

                int currentEntry = 0;
                foreach (ZipArchiveEntry entry in archive.Entries)
                {
                    installStatusLabel.Text = "Extracting: " + entry.FullName;
                    string destinationPath = Path.GetFullPath(Path.Combine(ctx.installPath, entry.FullName));
                    // Ensure the destination directory exists
                    string destinationDir = Path.GetDirectoryName(destinationPath)!;
                    if (!Directory.Exists(destinationDir))
                    {
                        Directory.CreateDirectory(destinationDir);
                    }
                    if (!string.IsNullOrEmpty(entry.Name))
                    {
                        // Extract the file
                        entry.ExtractToFile(destinationPath, overwrite: true);
                    }

                    currentEntry++;
                    installProgress.Value = currentEntry;
                    Application.DoEvents();
                }
                return true;
            }
            catch (Exception ex)
            {
                MessageBox.Show("An error occurred while extracting files: " + ex.Message, "Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                Application.Exit();
                return false;
            }
        }

        private bool ExtractRPAs()
        {
            installStatusLabel.Text = "Extracting game assets...";
            installProgress.Maximum = 6;
            installProgress.Value = 0;
            try
            {
                var assembly = Assembly.GetExecutingAssembly();
                string resourceName = InstallerResources.rpaExtractResourceName;
                using Stream? stream = assembly.GetManifestResourceStream(resourceName);
                if (stream == null)
                {
                    throw new FileNotFoundException("Could not find embedded resource", resourceName);
                }
                installProgress.Value = 1;
                Application.DoEvents();

                // Copy rpaExtract.exe to installation directory
                string rpaExtractPath = Path.Combine(ctx.installPath, "rpaExtract.exe");
                using (var fileStream = new FileStream(rpaExtractPath, FileMode.Create, FileAccess.Write))
                {
                    stream.CopyTo(fileStream);
                    fileStream.Flush();
                }
                installProgress.Value = 2;
                Application.DoEvents();

                // Run on images.rpa
                string ddlcGameFolder = Path.Combine(ctx.ddlcFolder, "game");
                foreach (string rpaFile in AssetsPage.RequiredRpas)
                {
                    string path = Path.Combine(ddlcGameFolder, rpaFile);
                    if (File.Exists(path))
                    {
                        RunRPAExtract(path);
                    }
                    else
                    {
                        throw new FileNotFoundException("Could not find RPA file: " + rpaFile);
                    }
                    installProgress.Value++;
                    Application.DoEvents();
                }

                string imagesRpaPath = Path.Combine(ddlcGameFolder, "images.rpa");

                string imagesFolder = Path.Combine(ddlcGameFolder, "images");
                string guiFolder = Path.Combine(ddlcGameFolder, "gui");
                string sfxFolder = Path.Combine(ddlcGameFolder, "sfx");
                string bgmFolder = Path.Combine(ddlcGameFolder, "bgm");
                if (!Directory.Exists(imagesFolder) ||
                    !Directory.Exists(guiFolder) ||
                    !Directory.Exists(sfxFolder) ||
                    !Directory.Exists(bgmFolder))
                {
                    throw new Exception("RPA extraction did not produce expected folders.");
                }

                // Move extracted folders to installation directory (RemoveOldAssets
                // already deleted the previous ones)
                string assetsFolder = Path.Combine(ctx.installPath, "assets");
                Directory.CreateDirectory(assetsFolder);

                string destImagesFolder = Path.Combine(assetsFolder, "images");
                string destGuiFolder = Path.Combine(assetsFolder, "gui");
                string destSfxFolder = Path.Combine(assetsFolder, "sfx");
                string destBgmFolder = Path.Combine(assetsFolder, "bgm");
                FolderMove.Move(imagesFolder, destImagesFolder);
                FolderMove.Move(guiFolder, destGuiFolder);
                FolderMove.Move(sfxFolder, destSfxFolder);
                FolderMove.Move(bgmFolder, destBgmFolder);
                installProgress.Value = 6;
                Application.DoEvents();
                return true;
            }
            catch (Exception ex)
            {
                MessageBox.Show("An error occurred while extracting game assets: " + ex.Message, "Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                Application.Exit();
                return false;
            }
        }

        private void RunRPAExtract(string rpaPath)
        {
            ProcessStartInfo startInfo = new()
            {
                FileName = Path.Combine(ctx.installPath, "rpaExtract.exe"),
                Arguments = $"\"{rpaPath}\"",
                CreateNoWindow = true,
                UseShellExecute = false,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                RedirectStandardInput = true,
            };
            using Process process = Process.Start(startInfo)!;
            process.StandardInput.WriteLine();
            process.WaitForExit();
            if (process.ExitCode != 0)
            {
                string errorOutput = process.StandardError.ReadToEnd();
                throw new Exception("RPA extraction failed: " + errorOutput);
            }
        }

        private void CreateShortcuts()
        {
            installStatusLabel.Text = "Creating shortcuts...";
            try
            {
                // Get paths
                string executablePath = Path.Combine(ctx.installPath, "DDLCDesktop.exe");
                string desktopPath = Environment.GetFolderPath(Environment.SpecialFolder.Desktop);
                // Start Menu\Programs\DDLCDesktop (the uninstaller removes this folder)
                string startMenuPath = Path.Combine(
                    Environment.GetFolderPath(Environment.SpecialFolder.Programs), "DDLCDesktop");

                // Create shortcuts using Shell.Link COM object
                dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell")!)!;

                void CreateShortcut(string shortcutPath)
                {
                    dynamic shortcut = shell.CreateShortcut(shortcutPath);
                    shortcut.TargetPath = executablePath;
                    shortcut.WorkingDirectory = ctx.installPath;
                    shortcut.Description = "DDLC Desktop";
                    shortcut.IconLocation = executablePath;
                    shortcut.Save();
                    Marshal.FinalReleaseComObject(shortcut);
                }

                if (ctx.createDesktopShortcut)
                {
                    CreateShortcut(Path.Combine(desktopPath, "DDLC Desktop.lnk"));
                }
                if (ctx.createStartMenuShortcut)
                {
                    Directory.CreateDirectory(startMenuPath);
                    CreateShortcut(Path.Combine(startMenuPath, "DDLC Desktop.lnk"));
                }

                Marshal.FinalReleaseComObject(shell);
            }
            catch (Exception ex)
            {
                MessageBox.Show("An error occurred while creating shortcuts: " + ex.Message, "Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
                Application.Exit();
            }
        }

    }
}
