using Xunit;

namespace VsFix;

public class SampleTests
{
    [Fact]
    public void Passes() => Assert.Equal(2, 1 + 1);

    [Fact]
    public void Fails() => Assert.Equal(3, 1 + 1);
}
