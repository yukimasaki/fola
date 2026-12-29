using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Windows.Forms;
using Windows.Foundation;
using Windows.Security.Credentials.UI;

static class Hello
{
    [ComImport, Guid("39E050C3-4E74-441A-8DC0-B81104DF949C"), InterfaceType(ComInterfaceType.InterfaceIsIInspectable)]
    interface IVerifier
    {
        [return: MarshalAs(UnmanagedType.IInspectable)]
        object Request(IntPtr hwnd, [MarshalAs(UnmanagedType.HString)] string message, ref Guid iid);
    }

    internal static bool Verify(IntPtr owner)
    {
        var factory = (IVerifier)WindowsRuntimeMarshal.GetActivationFactory(typeof(UserConsentVerifier));
        var iid = new Guid("fd596ffd-2318-558f-9dbe-d21df43764a5");
        var op = (IAsyncOperation<UserConsentVerificationResult>)factory.Request(owner, Program.T("profile.hello_verify"), ref iid);
        var task = op.AsTask();
        while (!task.IsCompleted)
        {
            Application.DoEvents();
            System.Threading.Thread.Sleep(25);
        }

        return task.Result == UserConsentVerificationResult.Verified;
    }
}
