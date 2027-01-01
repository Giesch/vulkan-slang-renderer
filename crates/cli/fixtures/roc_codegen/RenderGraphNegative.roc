import pf.ResourcePlanner
import pf.RenderGraph
import pf.RasterState
import BasicTriangle
import Particles
import RocBlocks
import VertexPullingFloat3

## The positive control for the real-Roc gate's negative typecheck cases:
## each case swaps `checked` for a misuse of the render graph API that must
## fail to typecheck.
RenderGraphNegative := {}

(planner1, vertices) = ResourcePlanner.singleton_buffer(ResourcePlanner.empty, "vertices", BasicTriangle.Vertex.packer, [])

(planner2, indices) = ResourcePlanner.index_buffer(planner1, "indices", [0, 1, 2], 3)

(planner3, params) = ResourcePlanner.uniform_buffer(planner2, "params", BasicTriangle.params)

(planner4, pipe) = ResourcePlanner.graphics_pipeline(planner3, { name: "triangle", shader: BasicTriangle.shader, uniform: params, raster: RasterState.default })

(planner5, particles) = ResourcePlanner.singleton_buffer(planner4, "particles", Particles.Particle.packer, [])

(planner6, block_params) = ResourcePlanner.uniform_buffer(planner5, "block_params", RocBlocks.params)

(planner7, blocks_pipe) = ResourcePlanner.graphics_pipeline(planner6, { name: "blocks", shader: RocBlocks.shader, uniform: block_params, raster: RasterState.default })

(planner8, pull_params) = ResourcePlanner.uniform_buffer(planner7, "pull", VertexPullingFloat3.params)

(planner9, pairs) = ResourcePlanner.immutable_buffer(planner8, "pairs", VertexPullingFloat3.PairVertex.packer, [])

(planner10, tails) = ResourcePlanner.immutable_buffer(planner9, "tails", VertexPullingFloat3.TailVertex.packer, [])

(planner11, wides) = ResourcePlanner.immutable_buffer(planner10, "wides", VertexPullingFloat3.WideVertex.packer, [])

(planner12, commands) = ResourcePlanner.indirect_buffer(planner11, "commands", [])

(planner13, pull_pipe) = ResourcePlanner.graphics_indirect_pipeline(planner12, { name: "pull", shader: VertexPullingFloat3.shader, uniform: pull_params, raster: RasterState.default })

(planner14, block_pairs) = ResourcePlanner.immutable_buffer(planner13, "block_pairs", RocBlocks.PairVertex.packer, [])

(planner15, block_tails) = ResourcePlanner.immutable_buffer(planner14, "block_tails", RocBlocks.TailVertex.packer, [])

(_planner, source) = ResourcePlanner.texture(planner15, "source", 4, 4, Rgba32Float)

pull_bindings = { pairs: pairs.addr(), tails: tails.addr(), wides: wides.addr() }

pulled = RenderGraph.draw_indexed_indirect(pull_pipe, indices, pull_params, commands, 0, 1, pull_bindings)

block_bindings = { pairs: block_pairs.addr(), tex: source.read(), tails: block_tails.addr().as_read() }

triangle_bindings = { vertices: vertices.addr() }

raster = RasterState.default

checked = RenderGraph.draw_indexed(pipe, indices, params, triangle_bindings)
