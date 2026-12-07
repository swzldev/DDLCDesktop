using System.Security;

namespace Installer
{
    /// <summary>
    /// Checks what the installer can do in a folder by trying it, with its current rights.
    /// (The manifest's asInvoker level turns off UAC file virtualisation, so writes to
    /// protected folders fail instead of being silently redirected.) When a check fails,
    /// the installer offers to restart as administrator (see <see cref="Elevation"/>).
    /// </summary>
    internal static class FolderAccess
    {
        /// <summary>Whether the file exists and can be opened for reading.</summary>
        public static bool CanReadFile(string path)
        {
            try
            {
                using FileStream _ = File.OpenRead(path);
                return true;
            }
            catch (Exception e) when (IsAccessError(e))
            {
                return false;
            }
        }

        /// <summary>
        /// Whether files and folders can be created, written and deleted in
        /// <paramref name="folder"/>. Tested with a temporary folder that is removed again.
        /// </summary>
        public static bool CanWrite(string folder)
        {
            string probe = Path.Combine(folder, ".ddlcdesktop-write-test-" + Guid.NewGuid().ToString("N"));
            try
            {
                Directory.CreateDirectory(probe);
                File.WriteAllText(Path.Combine(probe, "test.txt"), "test");
                Directory.Delete(probe, true);
                return true;
            }
            catch (Exception e) when (IsAccessError(e))
            {
                try
                {
                    if (Directory.Exists(probe))
                    {
                        Directory.Delete(probe, true);
                    }
                }
                catch (Exception cleanup) when (IsAccessError(cleanup)) { }
                return false;
            }
        }

        private static bool IsAccessError(Exception e) =>
            e is UnauthorizedAccessException or IOException or SecurityException;
    }
}
