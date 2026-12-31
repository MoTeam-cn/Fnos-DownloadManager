const path = require('node:path');
const webpack = require('webpack');
const { VueLoaderPlugin } = require('vue-loader');
const HtmlWebpackPlugin = require('html-webpack-plugin');
const MiniCssExtractPlugin = require('mini-css-extract-plugin');
const CssMinimizerPlugin = require('css-minimizer-webpack-plugin');

const isDev = process.env.NODE_ENV !== 'production';

/** @type {import('webpack').Configuration} */
module.exports = {
  mode: isDev ? 'development' : 'production',
  entry: { app: './src/main.ts' },
  devtool: isDev ? 'eval-cheap-module-source-map' : false,
  output: {
    path: path.resolve(__dirname, 'dist'),
    publicPath: '/',
    filename: isDev ? 'js/[name].js' : 'js/[name].[contenthash:8].js',
    chunkFilename: isDev ? 'js/[name].chunk.js' : 'js/[name].[contenthash:8].chunk.js',
    assetModuleFilename: 'assets/[name].[hash:8][ext]',
    clean: true,
  },
  resolve: {
    extensions: ['.ts', '.mjs', '.js', '.vue', '.scss', '.css'],
    alias: { '@': path.resolve(__dirname, 'src') },
  },
  module: {
    rules: [
      { test: /\.vue$/, loader: 'vue-loader' },
      {
        test: /\.ts$/,
        loader: 'ts-loader',
        options: { appendTsSuffixTo: [/\.vue$/], transpileOnly: true },
        exclude: /node_modules/,
      },
      {
        test: /\.scss$/,
        use: [isDev ? 'style-loader' : MiniCssExtractPlugin.loader, 'css-loader', 'sass-loader'],
      },
      { test: /\.css$/, use: [isDev ? 'style-loader' : MiniCssExtractPlugin.loader, 'css-loader'] },
      { test: /\.md$/, type: 'asset/source' },
      { test: /\.(png|jpe?g|gif|svg|woff2?|eot|ttf)$/, type: 'asset/resource' },
    ],
  },
  plugins: [
    new VueLoaderPlugin(),
    new HtmlWebpackPlugin({
      template: 'index.html',
      favicon: 'public/favicon.svg',
      title: 'MoDL',
      meta: { description: 'MoDL — fnOS 上的 Aria2 下载管理器' },
    }),
    new webpack.DefinePlugin({
      __VUE_OPTIONS_API__: 'true',
      __VUE_PROD_DEVTOOLS__: 'false',
      __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
      __VUE_I18N_FULL_INSTALL__: 'true',
      __VUE_I18N_LEGACY_API__: 'false',
      // Production bundle served by modl-server defaults to the real API; dev server stays mock-first.
      __MODL_DEFAULT_API_MODE__: JSON.stringify(isDev ? 'mock' : 'http'),
    }),
    ...(isDev ? [] : [new MiniCssExtractPlugin({ filename: 'css/[name].[contenthash:8].css' })]),
  ],
  optimization: {
    minimize: !isDev,
    minimizer: ['...', new CssMinimizerPlugin({ parallel: false })],
    runtimeChunk: 'single',
    splitChunks: {
      chunks: 'all',
      cacheGroups: {
        vuetify: {
          test: /[\\/]node_modules[\\/]vuetify[\\/]/,
          name: 'vuetify',
          priority: 20,
        },
        vendor: {
          test: /[\\/]node_modules[\\/]/,
          name: 'vendor',
          priority: 10,
        },
      },
    },
  },
  performance: { hints: false },
  devServer: {
    port: 5188,
    host: '0.0.0.0',
    hot: true,
    historyApiFallback: true,
    allowedHosts: 'all',
    static: { directory: path.resolve(__dirname, 'public'), publicPath: '/' },
    client: { overlay: { errors: true, warnings: false } },
    // 真实后端（S1）跑在 16800；mock 模式下不会发 /api 请求，这组代理只在 http 模式生效。
    proxy: [
      { context: ['/api'], target: 'http://127.0.0.1:16800', changeOrigin: false },
      { context: ['/jsonrpc'], target: 'http://127.0.0.1:16800', changeOrigin: false },
      // Per-boot signer bootstrap and its generated script live outside /api.
      { context: ['/assets/pre.js', '/preSign'], target: 'http://127.0.0.1:16800', changeOrigin: false },
    ],
  },
};
