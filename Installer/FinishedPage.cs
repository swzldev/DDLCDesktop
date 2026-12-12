using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Data;
using System.Drawing;
using System.Text;
using System.Windows.Forms;
using System.IO;
using System.Diagnostics;

namespace Installer
{
    public partial class FinishedPage : UserControl, IWizardPage
    {
        /// <summary>The DDLC Desktop Discord server (the app's DISCORD_INVITE in services/mod.rs).</summary>
        private const string DiscordInvite = "https://discord.gg/ffYpaKHXyq";

        private InstallerContext ctx;

        public string Title => "Finished";
        public string Description => "DDLCDesktop has successfully been installed onto your system.";
        public ButtonLayout ButtonLayout => ButtonLayout.Finish;

        public bool CanButtonRight() => true;
        public bool CanButtonLeft() => false;
        public void OnEnterPage() { }
        public void OnLeavePage()
        {
            if (startDDLCDesktop.Checked)
            {
                StartDDLCDesktop();
            }
        }

        public FinishedPage(InstallerContext ctx)
        {
            this.ctx = ctx;
            InitializeComponent();
            linkLabel1.Text = DiscordInvite.Replace("https://", "");
            linkLabel1.LinkClicked += (_, _) => OpenDiscord();
        }

        private static void OpenDiscord()
        {
            try
            {
                Elevation.OpenUrlUnelevated(DiscordInvite);
            }
            catch (Exception)
            {
                MessageBox.Show($"Failed to open web browser. Please visit {DiscordInvite} manually.", "Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
        }

        private void StartDDLCDesktop()
        {
            try
            {
                // Never as administrator, even if the installer is.
                Elevation.StartUnelevated(Path.Combine(ctx.installPath, "DDLCDesktop.exe"), ctx.installPath);
            }
            catch (Exception ex)
            {
                MessageBox.Show("Failed to start DDLCDesktop: " + ex.Message, "Error", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
        }
    }
}
