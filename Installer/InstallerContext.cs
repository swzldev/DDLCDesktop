using System;
using System.Collections.Generic;
using System.Text;

namespace Installer
{
    public class InstallerContext
    {
        public string ddlcFolder = string.Empty;
        public string installPath = string.Empty;

        public bool createStartMenuShortcut = true;
        public bool createDesktopShortcut = true;

        /// <summary>
        /// A folder to install into that was chosen before restarting as administrator.
        /// The options page validates it again (with the new rights) and then uses it.
        /// </summary>
        public string requestedInstallFolder = string.Empty;

        /// <summary>The wizard pages a restart can open on (the assets and options pages).</summary>
        public const int AssetsPage = 1;
        public const int OptionsPage = 2;

        /// <summary>
        /// Command-line arguments that recreate these choices in a restarted installer,
        /// opening on <paramref name="page"/>. The folder arguments replace the current ones.
        /// </summary>
        public List<string> ToArgs(int page, string? ddlcFolder = null, string? installFolder = null)
        {
            List<string> args = ["--page", page.ToString()];
            string ddlc = ddlcFolder ?? this.ddlcFolder;
            if (!string.IsNullOrEmpty(ddlc))
            {
                args.AddRange(["--ddlc", ddlc]);
            }
            if (!string.IsNullOrEmpty(installFolder))
            {
                args.AddRange(["--install-folder", installFolder]);
            }
            if (!createStartMenuShortcut)
            {
                args.Add("--no-start-menu");
            }
            if (!createDesktopShortcut)
            {
                args.Add("--no-desktop");
            }
            return args;
        }

        /// <summary>Reads what <see cref="ToArgs"/> wrote.</summary>
        public static InstallerContext FromArgs(string[] args, out int startPage)
        {
            InstallerContext ctx = new();
            startPage = 0;
            for (int i = 0; i < args.Length; i++)
            {
                string? value = i + 1 < args.Length ? args[i + 1] : null;
                switch (args[i])
                {
                    case "--page" when int.TryParse(value, out int page):
                        startPage = Math.Clamp(page, 0, OptionsPage);
                        i++;
                        break;
                    case "--ddlc" when value != null:
                        ctx.ddlcFolder = value;
                        i++;
                        break;
                    case "--install-folder" when value != null:
                        ctx.requestedInstallFolder = value;
                        i++;
                        break;
                    case "--no-start-menu":
                        ctx.createStartMenuShortcut = false;
                        break;
                    case "--no-desktop":
                        ctx.createDesktopShortcut = false;
                        break;
                }
            }
            return ctx;
        }
    }
}
