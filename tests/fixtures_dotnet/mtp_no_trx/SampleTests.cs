using Microsoft.VisualStudio.TestTools.UnitTesting;

namespace MtpNoTrxFix;

[TestClass]
public class SampleTests
{
    [TestMethod]
    public void Passes() => Assert.AreEqual(2, 1 + 1);

    [TestMethod]
    public void Fails() => Assert.AreEqual(3, 1 + 1);
}
