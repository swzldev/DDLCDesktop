using System.Diagnostics;

namespace Installer
{
    internal static class FolderMove
    {
        /// <summary>
        /// Moves a folder like <see cref="Directory.Move"/>, but also works across drives
        /// (e.g. DDLC in a Steam library on D: and DDLCDesktop installed on C:), where it
        /// copies everything and then deletes the source.
        /// </summary>
        public static void Move(string source, string destination)
        {
            if (string.Equals(Path.GetPathRoot(Path.GetFullPath(source)), Path.GetPathRoot(Path.GetFullPath(destination)), StringComparison.OrdinalIgnoreCase))
            {
                try
                {
                    Directory.Move(source, destination);
                    InheritPermissions(destination);
                    return;
                }
                catch (IOException) when (!Directory.Exists(destination))
                {
                    // Same drive letter but a different volume (e.g. a mounted folder): copy instead.
                }
            }

            Copy(source, destination);
            Directory.Delete(source, true);
        }

        /// <summary>
        /// A moved folder keeps the permissions it had in the DDLC folder (e.g. read-only for
        /// users under Program Files, or owned by Administrators when the installer ran
        /// elevated), which would stop a later install or uninstall without administrator
        /// rights from replacing it. This makes it and everything in it take the install
        /// folder's permissions instead, as copied files would.
        /// </summary>
        private static void InheritPermissions(string folder)
        {
            try
            {
                ProcessStartInfo psi = new()
                {
                    FileName = Path.Combine(Environment.SystemDirectory, "icacls.exe"),
                    CreateNoWindow = true,
                    UseShellExecute = false,
                };
                foreach (string arg in new[] { folder, "/reset", "/T", "/C", "/Q" })
                {
                    psi.ArgumentList.Add(arg);
                }
                using Process process = Process.Start(psi)!;
                process.WaitForExit();
            }
            catch (Exception)
            {
                // The files still work; only replacing them later may need administrator.
            }
        }

        private static void Copy(string source, string destination)
        {
            Directory.CreateDirectory(destination);
            foreach (string file in Directory.GetFiles(source))
            {
                File.Copy(file, Path.Combine(destination, Path.GetFileName(file)), overwrite: true);
            }
            foreach (string folder in Directory.GetDirectories(source))
            {
                Copy(folder, Path.Combine(destination, Path.GetFileName(folder)));
            }
        }
    }
}
