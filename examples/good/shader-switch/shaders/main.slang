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
[shader("fragment")]
float4 blueMain(VertexOutput input) : SV_Target { return float4(0.1, 0.2, 0.8, 1.0); }
[shader("fragment")]
float4 greenMain(VertexOutput input) : SV_Target { return float4(0.1, 0.8, 0.2, 1.0); }
