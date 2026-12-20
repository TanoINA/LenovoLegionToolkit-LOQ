using System;
using System.ComponentModel;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;

namespace LenovoLegionToolkit.CLI.Lib;

public static class IpcPipeSecurity
{
    public const string MediumIntegrityLabelSddl = "S:(ML;;NW;;;ME)";

    private const uint SDDL_REVISION_1 = 1;
    private const uint SE_KERNEL_OBJECT = 6;
    private const uint DACL_SECURITY_INFORMATION = 0x00000004;
    private const uint LABEL_SECURITY_INFORMATION = 0x00000010;

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool ConvertStringSecurityDescriptorToSecurityDescriptorW(
        string stringSecurityDescriptor,
        uint stringSDRevision,
        out IntPtr securityDescriptor,
        IntPtr securityDescriptorSize);

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool ConvertSecurityDescriptorToStringSecurityDescriptorW(
        IntPtr securityDescriptor,
        uint requestedStringSDRevision,
        uint securityInformation,
        out IntPtr stringSecurityDescriptor,
        IntPtr stringSecurityDescriptorLen);

    [DllImport("advapi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetSecurityDescriptorSacl(
        IntPtr pSecurityDescriptor,
        [MarshalAs(UnmanagedType.Bool)] out bool lpbSaclPresent,
        out IntPtr pSacl,
        [MarshalAs(UnmanagedType.Bool)] out bool lpbSaclDefaulted);

    [DllImport("advapi32.dll")]
    private static extern uint SetSecurityInfo(
        SafeHandle handle,
        uint objectType,
        uint securityInfo,
        IntPtr psidOwner,
        IntPtr psidGroup,
        IntPtr pDacl,
        IntPtr pSacl);

    [DllImport("advapi32.dll")]
    private static extern uint GetSecurityInfo(
        SafeHandle handle,
        uint objectType,
        uint securityInfo,
        out IntPtr ppsidOwner,
        out IntPtr ppsidGroup,
        out IntPtr ppDacl,
        out IntPtr ppSacl,
        out IntPtr ppSecurityDescriptor);

    [DllImport("kernel32.dll")]
    private static extern IntPtr LocalFree(IntPtr hMem);

    public static PipeSecurity CreateDaclForUser(SecurityIdentifier userSid)
    {
        ArgumentNullException.ThrowIfNull(userSid);

        var security = new PipeSecurity();
        security.SetAccessRuleProtection(true, false);
        security.AddAccessRule(new PipeAccessRule(userSid, PipeAccessRights.ReadWrite, AccessControlType.Allow));
        return security;
    }

    public static NamedPipeServerStream CreateServerStream(string pipeName, SecurityIdentifier userSid)
    {
        var security = CreateDaclForUser(userSid);
        var pipe = NamedPipeServerStreamAcl.Create(
            pipeName,
            PipeDirection.InOut,
            1,
            PipeTransmissionMode.Message,
            PipeOptions.Asynchronous,
            0,
            0,
            security,
            inheritability: default,
            additionalAccessRights: PipeAccessRights.TakeOwnership);

        try
        {
            ApplyMediumIntegrityLabel(pipe.SafePipeHandle);
            return pipe;
        }
        catch
        {
            pipe.Dispose();
            throw;
        }
    }

    public static void ApplyMediumIntegrityLabel(SafeHandle pipeHandle)
    {
        ArgumentNullException.ThrowIfNull(pipeHandle);

        if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(MediumIntegrityLabelSddl, SDDL_REVISION_1, out var pSd, IntPtr.Zero))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Failed to build Medium integrity label security descriptor.");

        try
        {
            if (!GetSecurityDescriptorSacl(pSd, out var saclPresent, out var pSacl, out _) || !saclPresent)
                throw new Win32Exception(Marshal.GetLastWin32Error(), "Failed to extract mandatory label SACL.");

            var status = SetSecurityInfo(pipeHandle, SE_KERNEL_OBJECT, LABEL_SECURITY_INFORMATION, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, pSacl);
            if (status != 0)
                throw new Win32Exception((int)status, "Failed to apply Medium integrity label to named pipe.");
        }
        finally
        {
            LocalFree(pSd);
        }
    }

    public static string ReadKernelSddl(SafeHandle pipeHandle)
    {
        ArgumentNullException.ThrowIfNull(pipeHandle);

        const uint info = DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
        var status = GetSecurityInfo(pipeHandle, SE_KERNEL_OBJECT, info, out _, out _, out _, out _, out var pSd);
        if (status != 0)
            throw new Win32Exception((int)status, "Failed to query named pipe security descriptor.");

        try
        {
            if (!ConvertSecurityDescriptorToStringSecurityDescriptorW(pSd, SDDL_REVISION_1, info, out var pSddl, IntPtr.Zero))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "Failed to format named pipe SDDL.");

            try
            {
                return Marshal.PtrToStringUni(pSddl) ?? string.Empty;
            }
            finally
            {
                LocalFree(pSddl);
            }
        }
        finally
        {
            LocalFree(pSd);
        }
    }
}
