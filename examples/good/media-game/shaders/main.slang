[[vk::binding(0, 0)]] ConstantBuffer<float4x4> transform;
struct VertexInput {
    [[vk::location(0)]] float4 position;
    [[vk::location(1)]] float2 uv;
};
struct VertexOutput {
    float4 position : SV_Position;
    [[vk::location(0)]] float2 uv : TEXCOORD0;
};
[shader("vertex")]
VertexOutput vertexMain(VertexInput input) {
    VertexOutput output;
    output.position = mul(transform, input.position);
    output.uv = input.uv;
    return output;
}
[[vk::binding(1, 0)]] Texture2D<float4> gamepkgTexture;
[[vk::binding(2, 0)]] SamplerState gamepkgSampler;
[shader("fragment")]
float4 blueMain(VertexOutput input) : SV_Target {
    return gamepkgTexture.Sample(gamepkgSampler, input.uv);
}
[shader("fragment")]
float4 fragmentMain(VertexOutput input) : SV_Target { return float4(0.2, 0.7, 0.8, 1.0); }
