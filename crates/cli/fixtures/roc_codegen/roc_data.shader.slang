#language slang 2026

module roc_data;

// Test: a graphics shader with a pure-data parameter block and no push block.

struct Tint { float4 color; }
ParameterBlock<Tint> tint;

[shader("vertex")]
float4 vertexMain(uint vertexId : SV_VertexID) : SV_Position {
    return float4(float(vertexId), 0.0, 0.0, 1.0);
}

[shader("fragment")]
float4 fragmentMain() : SV_Target {
    return tint.color;
}
