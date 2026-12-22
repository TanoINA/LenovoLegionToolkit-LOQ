using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Security.Cryptography;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using LenovoLegionToolkit.Lib.Extensions;
using LenovoLegionToolkit.Lib.Utils;

namespace LenovoLegionToolkit.Lib.PackageDownloader;

public abstract class AbstractPackageDownloader(HttpClientFactory httpClientFactory) : IPackageDownloader
{
    protected HttpClientFactory HttpClientFactory => httpClientFactory;

    public abstract Task<List<Package>> GetPackagesAsync(string machineType, OS os, IProgress<float>? progress = null, CancellationToken token = default);

    public async Task<string> DownloadPackageFileAsync(Package package, string location, IProgress<float>? progress = null, CancellationToken token = default)
    {
        using var httpClient = httpClientFactory.Create();

        var tempPath = Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString());

        try
        {
            await using (var fileStream = File.OpenWrite(tempPath))
                await httpClient.DownloadAsync(package.FileLocation, fileStream, progress, token).ConfigureAwait(false);

            await TryValidateChecksum(package, tempPath, httpClient, token).ConfigureAwait(false);

            var finalPath = BuildSafeDestinationPath(location, package.Title, package.FileName);

            File.Move(tempPath, finalPath, true);

            return finalPath;
        }
        catch
        {
            try
            {
                if (File.Exists(tempPath))
                    File.Delete(tempPath);
            }
            catch { /* Preserve the original download/validation exception. */ }

            throw;
        }
    }

    private static async Task TryValidateChecksum(Package package, string tempPath, HttpClient httpClient, CancellationToken token)
    {
        await using var fileStream = File.OpenRead(tempPath);
        using var managedSha256 = SHA256.Create();

        var fileSha256Bytes = await managedSha256.ComputeHashAsync(fileStream, token).ConfigureAwait(false);
        var fileSha256 = fileSha256Bytes.Aggregate(string.Empty, (current, b) => current + b.ToString("X2"));

        var expectedCrc = ExtractSha256Hash(package.FileCrc);
        if (!string.IsNullOrEmpty(expectedCrc) && fileSha256.Equals(expectedCrc, StringComparison.InvariantCultureIgnoreCase))
        {
            Log.Instance.Trace($"Package file checksum match. [fileName={package.FileName}, fileLocation={package.FileLocation}, fileCrc={package.FileCrc}]");
            return;
        }

        try
        {
            var externalSha256 = await httpClient.GetStringAsync($"{package.FileLocation}.sha256", token).ConfigureAwait(false);
            var expectedExternalSha256 = ExtractSha256Hash(externalSha256);
            if (!string.IsNullOrEmpty(expectedExternalSha256) && fileSha256.Equals(expectedExternalSha256, StringComparison.InvariantCultureIgnoreCase))
            {
                Log.Instance.Trace($"External file checksum match. [fileName={package.FileName}, fileLocation={package.FileLocation}, fileCrc={package.FileCrc}]");
                return;
            }
        }
        catch (HttpRequestException ex)
        {
            Log.Instance.Trace($"External file checksum not found. [statusCode={ex.StatusCode}, fileName={package.FileName}, fileLocation={package.FileLocation}, fileCrc={package.FileCrc}]");
        }

        Log.Instance.Trace($"File checksum mismatch. [fileName={package.FileName}, fileLocation={package.FileLocation}]");

        throw new InvalidDataException("File checksum mismatch");
    }

    public static string BuildSafeDestinationPath(string location, string title, string fileName)
    {
        var leafName = Path.GetFileName(fileName);
        if (string.IsNullOrWhiteSpace(leafName))
            leafName = "package";

        var sanitizedTitle = SanitizeFileName(title ?? string.Empty);
        var sanitizedLeafName = SanitizeFileName(leafName);
        var combinedName = $"{sanitizedTitle} - {sanitizedLeafName}";

        var fullLocation = Path.GetFullPath(location);
        var normalizedLocation = fullLocation.EndsWith(Path.DirectorySeparatorChar) || fullLocation.EndsWith(Path.AltDirectorySeparatorChar)
            ? fullLocation
            : fullLocation + Path.DirectorySeparatorChar;
        var finalPath = Path.GetFullPath(Path.Combine(fullLocation, combinedName));

        if (!finalPath.StartsWith(normalizedLocation, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("Invalid package file name");

        return finalPath;
    }

    public static string ExtractSha256Hash(string? content)
    {
        if (string.IsNullOrWhiteSpace(content))
            return string.Empty;

        return content.Trim().Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries).FirstOrDefault() ?? string.Empty;
    }

    private static string SanitizeFileName(string name)
    {
        var invalidChars = Regex.Escape(new string(Path.GetInvalidFileNameChars()));
        var invalidRegStr = string.Format(@"([{0}]*\.+$)|([{0}]+)", invalidChars);
        return Regex.Replace(name, invalidRegStr, "_");
    }
}
